//! Tauri commands (IPC). Every command is async and does its work on the
//! blocking pool (CLAUDE.md: heavy IO via spawn_blocking), so the UI thread
//! never waits on SQLite or the filesystem. Types mirror `src/ipc/types.ts`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tidy_core::classify::{learner, AiClassifier, RuleSet};
use tidy_core::config::{
    write_ai_settings, write_settings, AiPatch, OrganizeMode, ProviderConfig, ProviderKind,
    RootKind, SettingsPatch, TimeWindow, WatchRoot,
};
use tidy_core::engine::{new_batch_id, reindex_undo};
use tidy_core::index::IndexOptions;
use tidy_core::pending::{resolve, Decision, Resolution};
use tidy_core::search::{
    hybrid_search, search as fts_search, MatchedIn, Query, SearchHit, SearchMode, SearchOptions,
};
use tidy_core::store::PendingSource;

use crate::state::AppState;
use crate::{autostart, semantic, tray, watch, windows};

pub type CmdResult<T> = Result<T, String>;

/// Highlight markers (Unicode private use area): the frontend splits on
/// them and renders <mark> without ever using innerHTML.
const MARK_START: &str = "\u{E000}";
const MARK_END: &str = "\u{E001}";

pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn name_and_dir(p: &Path) -> (String, String) {
    (
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        p.parent().map(s).unwrap_or_default(),
    )
}

// ── status ──────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusDto {
    pub config_path: String,
    pub config_exists: bool,
    pub rules_path: String,
    pub rules_exists: bool,
    pub db_path: String,
    pub watching: Vec<String>,
    pub paused: bool,
    pub indexing: bool,
    pub pending_count: u64,
    pub files_indexed: u64,
    pub last_error: Option<String>,
    pub hotkey: String,
    /// "off" (not enabled) | "ready" | "unavailable" | "starting"
    pub ai_state: &'static str,
    /// Provider / model when ready, the reason otherwise.
    pub ai_detail: Option<String>,
    /// Network watch folders that are unreachable right now (paused).
    pub offline: Vec<String>,
    /// First-run wizard finished; watching (and moving) waits for it.
    pub onboarded: bool,
    /// Semantic search: "off" | "ready" | "unavailable" (repeated failures).
    pub semantic_state: &'static str,
    /// Model when on, why not otherwise.
    pub semantic_detail: Option<String>,
    /// (M11) Configured watch folders (also when not running).
    pub watch_total: usize,
    pub watch_paths: Vec<String>,
    /// (M13) `[[watch]] alias` per watch_paths entry (null = default name).
    pub watch_aliases: Vec<Option<String>>,
    /// (M11) Watch folders organized in place, and the distinct
    /// "지정 위치로 모으기" roots — the status bar's "정리 위치".
    pub organize_in_place: usize,
    pub organize_roots: Vec<String>,
    /// (M11) A newer release found by the last update check.
    pub update: Option<tidy_core::update::UpdateInfo>,
    /// (0.18.1) A long job running now (apply / undo…).
    pub job: Option<crate::job::JobDto>,
}

pub fn status(app: &AppHandle) -> StatusDto {
    let state = app.state::<AppState>();
    let (semantic_state, semantic_detail) = {
        let slot = state.semantic.lock().unwrap_or_else(|e| e.into_inner());
        match &slot.handle {
            Some(h) if h.sem.health().is_available() => ("ready", Some(h.sem.describe())),
            Some(h) => (
                "unavailable",
                Some(format!(
                    "{} — 연속 실패: {}",
                    h.sem.describe(),
                    h.sem.health().last_error().unwrap_or_default()
                )),
            ),
            None => ("off", slot.off.clone()),
        }
    };
    let ai = state
        .ai_state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    // (0.18.1) Never the app lock: a long apply holds it, and a window
    // without a status looks dead.
    let cfg = state.config();
    let (pending_count, files_indexed) = state
        .reader()
        .as_ref()
        .map(|st| {
            (
                st.pending_count().unwrap_or(0),
                st.index_stats().map(|s| s.files).unwrap_or(0),
            )
        })
        .unwrap_or((0, 0));
    let running = state
        .watch
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    StatusDto {
        config_path: s(&state.config_path),
        config_exists: state.config_path.is_file(),
        rules_path: s(&cfg.classify.rules),
        rules_exists: cfg.classify.rules.is_file(),
        db_path: s(&cfg.store.db_path()),
        watching: if running {
            cfg.watches.iter().map(|w| s(&w.path)).collect()
        } else {
            Vec::new()
        },
        paused: state.is_paused(),
        indexing: state.indexing.load(std::sync::atomic::Ordering::Relaxed),
        pending_count,
        files_indexed,
        last_error: state.last_error(),
        hotkey: cfg.general.hotkey.clone(),
        ai_state: match (&ai, cfg.ai.enabled) {
            (_, false) => "off",
            (Some(Ok(_)), _) => "ready",
            (Some(Err(_)), _) => "unavailable",
            (None, true) => "starting",
        },
        ai_detail: match ai {
            Some(Ok(m)) | Some(Err(m)) if cfg.ai.enabled => Some(m),
            _ => None,
        },
        offline: if running {
            state
                .offline
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .map(|p| s(p))
                .collect()
        } else {
            Vec::new()
        },
        onboarded: cfg.onboarded(),
        semantic_state,
        semantic_detail,
        watch_total: cfg.watches.len(),
        watch_paths: cfg.watches.iter().map(|w| s(&w.path)).collect(),
        watch_aliases: cfg.watches.iter().map(|w| w.alias.clone()).collect(),
        organize_in_place: crate::overview::organize_summary(&cfg.watches).0,
        organize_roots: crate::overview::organize_summary(&cfg.watches).1,
        update: crate::about::available(),
        job: state
            .job
            .lock()
            .map(|j| j.clone())
            .unwrap_or_else(|e| e.into_inner().clone()),
    }
}

#[tauri::command]
pub async fn get_status(app: AppHandle) -> CmdResult<StatusDto> {
    blocking(move || Ok(status(&app))).await
}

#[tauri::command]
pub async fn set_paused(app: AppHandle, paused: bool) -> CmdResult<StatusDto> {
    blocking(move || {
        tray::set_paused(&app, paused);
        Ok(status(&app))
    })
    .await
}

/// Files the user chose "무시" for (confirm popup / queue).
#[tauri::command]
pub async fn list_ignored(app: AppHandle) -> CmdResult<Vec<String>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let reader = state.reader();
        let store = reader.as_ref().ok_or("DB가 열려 있지 않습니다")?;
        Ok(store
            .list_ignored()
            .map_err(|e| e.to_string())?
            .iter()
            .map(|p| s(p))
            .collect())
    })
    .await
}

/// Take a file off the ignore list; it is organised again from now on.
#[tauri::command]
pub async fn unignore(app: AppHandle, path: String) -> CmdResult<bool> {
    blocking(move || {
        let state = app.state::<AppState>();
        let inner = state.lock_inner();
        let mover = inner.mover.as_ref().ok_or("DB가 열려 있지 않습니다")?;
        mover
            .store()
            .remove_ignored(Path::new(&path))
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn index_now(app: AppHandle) -> CmdResult<()> {
    watch::spawn_index(&app);
    Ok(())
}

/// "search" | "main" | "main:<tab>" | "confirm"
#[tauri::command]
pub async fn show_window(app: AppHandle, which: String) -> CmdResult<()> {
    match which.split_once(':') {
        Some(("main", tab)) => windows::show_main(&app, tab),
        _ if which == "main" => windows::show_main(&app, "activity"),
        _ if which == "search" => windows::show_search(&app),
        _ if which == "confirm" => windows::show_confirm(&app),
        _ if which == "wizard" => windows::show_wizard(&app),
        _ => return Err(format!("unknown window {which}")),
    }
    Ok(())
}

// ── search ──────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HitDto {
    pub path: String,
    pub name: String,
    pub dir: String,
    pub ext: Option<String>,
    pub size: u64,
    pub mtime: i64,
    /// name | content | both | filter | semantic
    pub matched_in: &'static str,
    pub name_highlight: String,
    pub snippet: String,
    pub text_status: &'static str,
    pub exists: bool,
    /// Cosine similarity to the query (semantic search only).
    pub similarity: Option<f32>,
    /// (M9) The path is an encrypted vault zip (🔒; "열기" decrypts a copy).
    pub vault: bool,
    /// (M9) "주민번호 2 · 이름+휴대전화 15" when judged personal.
    pub pii: Option<String>,
    /// (M15) The body text was read from the picture / scan (OCR).
    pub ocr: bool,
    /// (M16) The body has a description of the picture (vision model).
    pub vision: bool,
}

fn hit_dto(h: SearchHit) -> HitDto {
    let (name, dir) = name_and_dir(&h.file.path);
    HitDto {
        exists: h.file.path.exists(),
        path: s(&h.file.path),
        name,
        dir,
        ext: h.file.ext,
        size: h.file.size,
        mtime: h.file.mtime,
        matched_in: match h.matched_in {
            MatchedIn::Name => "name",
            MatchedIn::Content => "content",
            MatchedIn::Both => "both",
            MatchedIn::Filter => "filter",
            MatchedIn::Semantic => "semantic",
        },
        name_highlight: h.name_highlight,
        snippet: h.snippet,
        text_status: h.file.text_status.as_str(),
        similarity: h.similarity,
        vault: h.file.vault,
        pii: h
            .file
            .pii_flags
            .filter(|f| *f != 0)
            .map(|f| tidy_core::pii::summary(f, &h.file.pii_counts.unwrap_or_default())),
        ocr: h.file.ocr == Some(tidy_core::store::OcrState::Ok),
        vision: h.file.vision == Some(tidy_core::store::VisionState::Ok),
    }
}

fn search_opts(limit: Option<u32>) -> SearchOptions {
    SearchOptions {
        limit: limit.unwrap_or(50) as usize,
        mark_start: MARK_START.into(),
        mark_end: MARK_END.into(),
        snippet_tokens: 24,
    }
}

#[tauri::command]
pub async fn search(
    app: AppHandle,
    query: String,
    limit: Option<u32>,
    customer: Option<String>,
) -> CmdResult<Vec<HitDto>> {
    blocking(move || {
        let Some(q) = customer_query(&app, &query, customer.as_deref()) else {
            return Ok(Vec::new());
        };
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let state = app.state::<AppState>();
        let roots = state.config().queue_roots();
        // (0.21.1) Files deleted or moved away in Explorer since they were
        // indexed leave the index here and the search runs again, so the
        // list never offers a file that is not there (SPEC §14.33). An
        // unreachable NAS / drive does not count as gone.
        // (0.21.2) Until a page holds no gone file — after Explorer moved
        // a whole tree, the first pages can all be stale and stopping
        // after three rounds showed "파일 0건" while the real files
        // were further down. Bounded by time, not rounds.
        let started = std::time::Instant::now();
        let mut pruned = 0usize;
        let mut hits = Vec::new();
        for round in 0.. {
            hits = state.with_search(round == 0, |store| {
                fts_search(store, &q, &search_opts(limit))
            })?;
            let gone: Vec<std::path::PathBuf> = hits
                .iter()
                .filter(|h| tidy_core::pending::is_gone(&h.file.path, &roots))
                .map(|h| h.file.path.clone())
                .collect();
            if gone.is_empty() {
                break;
            }
            pruned += gone.len();
            state.with_search(false, |store| {
                gone.iter()
                    .try_for_each(|p| store.remove_file(p).map(|_| ()))
            })?;
            hits.retain(|h| !gone.contains(&h.file.path));
            if started.elapsed() >= PRUNE_BUDGET {
                break;
            }
        }
        if pruned > 0 {
            tracing::info!("검색: 없어진 파일 {pruned}개를 인덱스에서 뺌");
            crate::watch::refresh_index_soon(&app);
        }
        state
            .search_pruned
            .store(pruned, std::sync::atomic::Ordering::Relaxed);
        Ok(hits.into_iter().map(hit_dto).collect())
    })
    .await
}

/// (0.21.2) Time a search may spend dropping gone files before it shows
/// what it has (the index refresh catches up behind it).
const PRUNE_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);

/// (0.21.2) Whether the index is being re-scanned and how many gone files
/// the last search dropped, so the search window can say results may be
/// missing and search again when the scan ends (SPEC §14.33).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchIndexState {
    pub indexing: bool,
    pub pruned: usize,
}

#[tauri::command]
pub async fn search_index_state(app: AppHandle) -> CmdResult<SearchIndexState> {
    use std::sync::atomic::Ordering;
    let state = app.state::<AppState>();
    Ok(SearchIndexState {
        indexing: state.indexing.load(Ordering::SeqCst),
        pruned: state.search_pruned.load(Ordering::Relaxed),
    })
}

/// (0.21.0) Folders whose name has the search words, shown in their own
/// group after the files whose name matched (SPEC §14.32).
#[tauri::command]
pub async fn search_folders(
    app: AppHandle,
    query: String,
    limit: Option<u32>,
    customer: Option<String>,
) -> CmdResult<Vec<tidy_core::search::FolderHit>> {
    blocking(move || {
        let Some(q) = customer_query(&app, &query, customer.as_deref()) else {
            return Ok(Vec::new());
        };
        let limit = limit.unwrap_or(30) as usize;
        let mut found = app.state::<AppState>().with_search(false, |store| {
            tidy_core::search::search_folders(store, &q, limit, MARK_START, MARK_END)
        })?;
        // (0.21.1) A folder removed in Explorer: not offered; the index
        // catches up in the background.
        let before = found.len();
        found.retain(|f| f.path.is_dir());
        if found.len() < before {
            crate::watch::refresh_index_soon(&app);
        }
        Ok(found)
    })
    .await
}

/// (0.19.1) [중단] / Esc / closing the search window: stop the search
/// still running in the background (before, it ran on and every later
/// search waited behind it).
#[tauri::command]
pub async fn stop_search(app: AppHandle) -> CmdResult<()> {
    app.state::<AppState>().stop_search();
    Ok(())
}

/// (M12) The query, limited to a customer's folders when one is chosen;
/// `None` when that customer has no folder yet (nothing can match).
fn customer_query(app: &AppHandle, query: &str, customer: Option<&str>) -> Option<Query> {
    let mut q = Query::parse(query);
    if let Some(c) = customer.map(str::trim).filter(|c| !c.is_empty()) {
        let cfg = app.state::<AppState>().config();
        q.in_any = tidy_core::curate::customer_dirs(&cfg, c);
        if q.in_any.is_empty() {
            return None;
        }
    }
    Some(q)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResultDto {
    pub hits: Vec<HitDto>,
    /// "fts" (words only) | "hybrid" (words + meaning)
    pub mode: &'static str,
    /// The query read like a sentence/question.
    pub natural: bool,
    /// Why meaning did not take part, when it didn't.
    pub note: Option<String>,
}

/// Words + meaning (SPEC §5.6). Without an embedding model, or when it
/// fails or is slow, this is the plain word search with a note — never an
/// error because of the AI (CLAUDE.md rule 4).
#[tauri::command]
pub async fn search_semantic(
    app: AppHandle,
    query: String,
    limit: Option<u32>,
    customer: Option<String>,
) -> CmdResult<SearchResultDto> {
    blocking(move || {
        let Some(q) = customer_query(&app, &query, customer.as_deref()) else {
            return Ok(SearchResultDto {
                hits: Vec::new(),
                mode: "fts",
                natural: false,
                note: Some("이 고객사의 폴더가 아직 없습니다".into()),
            });
        };
        if q.is_empty() {
            return Ok(SearchResultDto {
                hits: Vec::new(),
                mode: "fts",
                natural: false,
                note: None,
            });
        }
        let opts = search_opts(limit);
        let out = match semantic::handle(&app) {
            Some(h) => {
                let store = h.store.lock().unwrap_or_else(|e| e.into_inner());
                let out =
                    hybrid_search(&store, Some(&h.sem), &q, &opts).map_err(|e| e.to_string())?;
                semantic::notify_health(&app, &h);
                out
            }
            None => {
                let state = app.state::<AppState>();
                let mut out =
                    state.with_search(false, |store| hybrid_search(store, None, &q, &opts))?;
                out.note = state
                    .semantic
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .off
                    .clone()
                    .map(|why| format!("의미검색 꺼짐 — 단어 검색만: {why}"));
                out
            }
        };
        Ok(SearchResultDto {
            mode: match out.mode {
                SearchMode::Fts => "fts",
                SearchMode::Hybrid => "hybrid",
            },
            natural: out.natural,
            note: out.note,
            hits: out.hits.into_iter().map(hit_dto).collect(),
        })
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticStatusDto {
    /// "off" | "ready" | "unavailable"
    pub state: &'static str,
    pub detail: Option<String>,
    /// Files with a current vector / indexed files.
    pub embedded: u64,
    pub files: u64,
}

#[tauri::command]
pub async fn semantic_status(app: AppHandle) -> CmdResult<SemanticStatusDto> {
    blocking(move || {
        let st = status(&app);
        let (embedded, files) = match semantic::handle(&app) {
            Some(h) => {
                let store = h.store.lock().unwrap_or_else(|e| e.into_inner());
                let v = store
                    .vector_stats(h.sem.model_key())
                    .map_err(|e| e.to_string())?;
                (v.embedded, v.files)
            }
            None => (0, st.files_indexed),
        };
        Ok(SemanticStatusDto {
            state: st.semantic_state,
            detail: st.semantic_detail,
            embedded,
            files,
        })
    })
    .await
}

/// Open a file with its app. A vault zip (M9) is decrypted to a temporary
/// copy first; the copy's path is returned (it is removed after
/// `security.open_ttl_minutes`).
#[tauri::command]
pub async fn open_path(app: AppHandle, path: String) -> CmdResult<Option<String>> {
    let vault = blocking({
        let app = app.clone();
        let path = path.clone();
        move || Ok(crate::security_cmds::is_vault_zip(&app, Path::new(&path)))
    })
    .await?;
    if vault {
        return crate::security_cmds::open_vault_file(app, path)
            .await
            .map(Some);
    }
    if crate::about::e2e_record(&format!("open:{path}")) {
        return Ok(None);
    }
    missing_check(&path)?;
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(None)
}

/// (0.21.1) Say it plainly instead of handing Windows a path it then
/// reports as not found (SPEC §14.33). The search window re-runs the
/// search on this (`MISSING_MARK`), which drops the file from the index.
fn missing_check(path: &str) -> CmdResult<()> {
    if Path::new(path).exists() {
        return Ok(());
    }
    Err(format!(
        "{MISSING_MARK}{path}\n이 자리에 없습니다 — 다른 곳으로 옮겨졌거나 지워졌습니다(드라이브·NAS가 연결되지 않았을 수도 있습니다)."
    ))
}

/// Start of the error `open_path` / `reveal_path` give for a missing path.
pub const MISSING_MARK: &str = "찾을 수 없음: ";

#[tauri::command]
pub async fn reveal_path(app: AppHandle, path: String) -> CmdResult<()> {
    if crate::about::e2e_record(&format!("reveal:{path}")) {
        return Ok(());
    }
    missing_check(&path)?;
    app.opener()
        .reveal_item_in_dir(PathBuf::from(path))
        .map_err(|e| e.to_string())
}

// ── pending / confirm ───────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDto {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub dir: String,
    pub suggested_dest: Option<String>,
    /// Rule name (source "rule").
    pub rule: Option<String>,
    /// "rule" | "ai"
    pub source: &'static str,
    /// AI confidence 0..1 and one-line reason (source "ai").
    pub confidence: Option<f64>,
    pub reason: Option<String>,
    /// AI-suggested new file name.
    pub suggested_name: Option<String>,
    pub created_at: i64,
    pub exists: bool,
    pub size: Option<u64>,
    /// (M9) Approving locks the file into an encrypted zip.
    pub encrypt: bool,
    /// (M9) "주민번호 2 · 이름+휴대전화 15" (badge "개인정보: …").
    pub pii: Option<String>,
    /// (M14) An identical file already has this name at the suggested
    /// folder: "똑같은 파일이 이미 있습니다" + three answers.
    pub duplicate_of: Option<String>,
    /// (0.18.0, SPEC §14.24) "어느 고객사 로그인가요?": the customers to
    /// pick from (the answer goes to `{고객사}/로그/{날짜} 로그`).
    pub ask_customer: Option<AskCustomerDto>,
    /// (0.19.0, SPEC §14.29) A folder the user made, moved whole: how many
    /// files are inside.
    pub folder_files: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AskCustomerDto {
    /// "2026-06-28 로그"
    pub what: String,
    /// The log family's name, remembered as the customer's alias on request.
    pub prefix: Option<String>,
    pub choices: Vec<tidy_core::curate::sense::CustomerChoice>,
}

#[tauri::command]
pub async fn list_pending(app: AppHandle) -> CmdResult<Vec<PendingDto>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let mut pruned = false;
        let (items, mut asks) = {
            let cfg = state.config();
            let reader = state.reader();
            let store = reader.as_ref().ok_or("DB가 열려 있지 않습니다")?;
            // (0.18.2) Files deleted in Explorer leave the queue on their own
            // (an unreachable NAS does not count as deleted).
            match tidy_core::pending::prune_gone(store, &cfg.queue_roots()) {
                Ok(gone) if !gone.is_empty() => {
                    tracing::info!("확인 대기에서 없는 파일 {}개 뺌", gone.len());
                    pruned = true;
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("확인 대기의 없는 파일 정리 실패: {e}"),
            }
            let items = store.list_pending().map_err(|e| e.to_string())?;
            let dict = tidy_core::curate::ContextDict::load(&cfg.curate.context).ok();
            // (0.18.0) Choices for "어느 고객사?" (the cache's customers too),
            // worked out once per folder (0.18.1: thousands of questions).
            let mut asks = std::collections::HashMap::new();
            let mut by_anchor: std::collections::HashMap<
                std::path::PathBuf,
                Vec<tidy_core::curate::sense::CustomerChoice>,
            > = std::collections::HashMap::new();
            for p in &items {
                if p.reason.as_deref() != Some(tidy_core::curate::sense::ASK_CUSTOMER_RULE) {
                    continue;
                }
                let Some(anchor) = p
                    .suggested_dest
                    .as_deref()
                    .and_then(|d| d.parent()?.parent())
                else {
                    continue;
                };
                let choices = by_anchor
                    .entry(anchor.to_path_buf())
                    .or_insert_with(|| {
                        tidy_core::curate::sense::customer_choices(
                            dict.as_ref(),
                            Some(store),
                            anchor,
                        )
                    })
                    .clone();
                asks.insert(p.id, choices);
            }
            (items, asks)
        };
        if pruned {
            watch::pending_changed(&app, false);
        }
        // (M14) The duplicate check may hash files: not under the app lock.
        Ok(items
            .into_iter()
            .map(|p| {
                let meta = std::fs::metadata(&p.path).ok();
                let (name, dir) = name_and_dir(&p.path);
                let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                let folder_reason = || {
                    p.reason.as_deref().map(|r| {
                        r.strip_prefix(tidy_core::engine::FOLDER_RULE)
                            .map(|x| x.trim_start_matches([' ', '—']).to_string())
                            .unwrap_or_else(|| r.to_string())
                    })
                };
                if is_dir {
                    let files = tidy_core::pending::count_files(&p.path, 100_000) as u64;
                    return PendingDto {
                        id: p.id,
                        path: s(&p.path),
                        name,
                        dir,
                        suggested_dest: p.suggested_dest.as_deref().map(s),
                        source: p.source.as_str(),
                        rule: Some(tidy_core::engine::FOLDER_RULE.to_string()),
                        reason: folder_reason(),
                        confidence: p.confidence,
                        suggested_name: None,
                        created_at: p.created_at,
                        exists: true,
                        size: None,
                        encrypt: false,
                        pii: None,
                        duplicate_of: None,
                        ask_customer: None,
                        folder_files: Some(files),
                    };
                }
                PendingDto {
                    id: p.id,
                    path: s(&p.path),
                    name,
                    dir,
                    suggested_dest: p.suggested_dest.as_deref().map(s),
                    source: p.source.as_str(),
                    rule: (p.source == PendingSource::Rule)
                        .then(|| p.reason.clone())
                        .flatten(),
                    reason: (p.source == PendingSource::Ai)
                        .then_some(p.reason)
                        .flatten(),
                    confidence: p.confidence,
                    suggested_name: p.suggested_name,
                    created_at: p.created_at,
                    exists: meta.as_ref().is_some_and(|m| m.is_file()),
                    size: meta.map(|m| m.len()),
                    encrypt: p.encrypt,
                    pii: p.pii.filter(|f| f.is_pii()).map(|f| f.summary()),
                    duplicate_of: p
                        .suggested_dest
                        .as_deref()
                        .filter(|_| !p.encrypt)
                        .and_then(|d| tidy_core::pending::duplicate_at_dest(&p.path, d, None))
                        .map(|e| s(&e)),
                    ask_customer: asks.remove(&p.id).map(|choices| AskCustomerDto {
                        what: p
                            .suggested_dest
                            .as_deref()
                            .and_then(|d| d.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        prefix: tidy_core::curate::sense::name_prefix(&p.path),
                        choices,
                    }),
                    folder_files: None,
                }
            })
            .collect())
    })
    .await
}

/// (0.18.0, SPEC §14.24) "어느 고객사?" answered with `customer` (a
/// choice or a new name): the folder to move the file to. With
/// `remember`, the log family's name becomes the customer's alias in the
/// dictionary first (next time no question). Moves nothing itself — the
/// app then resolves the item with this folder.
#[tauri::command]
pub async fn answer_customer(
    app: AppHandle,
    id: i64,
    customer: String,
    remember: bool,
) -> CmdResult<String> {
    blocking(move || {
        use tidy_core::curate::sense;
        let state = app.state::<AppState>();
        let inner = state.lock_inner();
        let mover = inner.mover.as_ref().ok_or("DB가 열려 있지 않습니다")?;
        let p = mover
            .store()
            .get_pending(id)
            .map_err(|e| e.to_string())?
            .ok_or("확인 대기에 없는 항목입니다")?;
        let sug = p.suggested_dest.ok_or("제안된 폴더가 없습니다")?;
        let ctx = inner.cfg.curate.context.clone();
        if remember {
            if let Err(e) = sense::remember_answer(&ctx, customer.trim(), &p.path) {
                tracing::warn!("alias not remembered: {e}");
            }
        }
        let dict = tidy_core::curate::ContextDict::load(&ctx).ok();
        let dest = sense::answer_dest(dict.as_ref(), Some(mover.store()), &sug, customer.trim())
            .ok_or("고객사 이름이 비어 있습니다")?;
        Ok(s(&dest))
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DecisionDto {
    #[serde(rename_all = "camelCase")]
    Move {
        dest_dir: Option<String>,
        #[serde(default)]
        new_name: Option<String>,
        /// (M14) "skip" | "rename" | "replace" for this move.
        #[serde(default)]
        on_duplicate: Option<tidy_core::config::DuplicatePolicy>,
    },
    Skip,
    Ignore,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolutionDto {
    /// moved | duplicate | already_in_place | skipped | ignored | gone
    pub kind: &'static str,
    pub path: String,
    pub dst: Option<String>,
    pub batch_id: Option<String>,
    /// (M14) Plain-Korean reason (duplicate: "똑같은 파일이 이미 …").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[tauri::command]
pub async fn resolve_pending(
    app: AppHandle,
    id: i64,
    decision: DecisionDto,
) -> CmdResult<ResolutionDto> {
    let res = blocking({
        let app = app.clone();
        move || {
            let batch = new_batch_id();
            resolve_one(&app, id, &decision.into(), &batch)
        }
    })
    .await;
    watch::pending_changed(&app, false);
    res
}

/// Bulk action from the queue screen. All moves share one batch id so a
/// single "마지막 이동 되돌리기" restores the whole selection (CLAUDE.md
/// rule 3). Items are processed in order; a failure does not stop the rest.
#[tauri::command]
pub async fn resolve_pending_batch(
    app: AppHandle,
    ids: Vec<i64>,
    decision: DecisionDto,
) -> CmdResult<Vec<Result<ResolutionDto, String>>> {
    let res = blocking({
        let app = app.clone();
        move || {
            let decision: Decision = decision.into();
            let batch = new_batch_id();
            let job =
                (ids.len() > 1).then(|| crate::job::begin(&app, "확인 대기 처리 중", ids.len()));
            Ok(ids
                .iter()
                .enumerate()
                .map(|(i, &id)| {
                    if let Some(j) = &job {
                        j.progress(i, ids.len());
                    }
                    resolve_one(&app, id, &decision, &batch)
                })
                .collect())
        }
    })
    .await;
    watch::pending_changed(&app, false);
    res
}

impl From<DecisionDto> for Decision {
    fn from(d: DecisionDto) -> Self {
        match d {
            DecisionDto::Move {
                dest_dir,
                new_name,
                on_duplicate,
            } => Decision::Move {
                dest_dir: dest_dir
                    .filter(|d| !d.trim().is_empty())
                    .map(|d| tidy_core::config::expand_home(Path::new(d.trim()))),
                new_name: new_name.filter(|n| !n.trim().is_empty()),
                on_duplicate,
            },
            DecisionDto::Skip => Decision::Skip,
            DecisionDto::Ignore => Decision::Ignore,
        }
    }
}

fn resolve_one(
    app: &AppHandle,
    id: i64,
    decision: &Decision,
    batch: &str,
) -> CmdResult<ResolutionDto> {
    let state = app.state::<AppState>();
    let inner = state.lock_inner();
    let mover = inner.mover.as_ref().ok_or("DB가 열려 있지 않습니다")?;
    let idx = IndexOptions::from_config(&inner.cfg);
    let r = resolve(mover, id, decision, batch, Some(&idx)).map_err(|e| {
        tracing::warn!(id, error = %e, "pending resolve failed");
        e.user_message()
    })?;
    Ok(match r {
        Resolution::Moved {
            src, dst, batch_id, ..
        } => {
            watch::emit_activity(app, "moved", &src, format!("→ {} [확인]", s(&dst)));
            ResolutionDto {
                kind: "moved",
                path: s(&src),
                dst: Some(s(&dst)),
                batch_id: Some(batch_id),
                message: None,
            }
        }
        Resolution::Duplicate { src, existing } => {
            watch::emit_duplicate(app, &src, &existing);
            ResolutionDto {
                kind: "duplicate",
                path: s(&src),
                dst: Some(s(&existing)),
                batch_id: None,
                message: Some(tidy_core::mover::duplicate_message(&existing)),
            }
        }
        Resolution::AlreadyInPlace { path } => simple("already_in_place", &path),
        Resolution::Skipped { path } => simple("skipped", &path),
        Resolution::Ignored { path } => simple("ignored", &path),
        Resolution::Gone { path } => simple("gone", &path),
    })
}

fn simple(kind: &'static str, p: &Path) -> ResolutionDto {
    ResolutionDto {
        kind,
        path: s(p),
        dst: None,
        batch_id: None,
        message: None,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoDto {
    pub restored: Vec<(String, String)>,
    pub conflicts: Vec<String>,
    /// (M14) Files sent to the trash that undo cannot bring back: the UI
    /// offers "휴지통 열기".
    pub in_trash: Vec<String>,
}

impl From<&tidy_core::mover::UndoReport> for UndoDto {
    fn from(r: &tidy_core::mover::UndoReport) -> Self {
        let trash =
            |c: &&tidy_core::mover::UndoConflict| c.reason == tidy_core::mover::TRASH_UNDO_HINT;
        Self {
            restored: r.restored.iter().map(|(a, b)| (s(a), s(b))).collect(),
            conflicts: r
                .conflicts
                .iter()
                .map(|c| {
                    let p = if trash(&c) { &c.src_path } else { &c.dst_path };
                    format!("{}: {}", s(p), c.reason)
                })
                .collect(),
            in_trash: r
                .conflicts
                .iter()
                .filter(trash)
                .map(|c| s(&c.src_path))
                .collect(),
        }
    }
}

/// Undo the most recent batch (same as `tidy undo --last`).
#[tauri::command]
pub async fn undo_last(app: AppHandle) -> CmdResult<Option<UndoDto>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let inner = state.lock_inner();
        let _job = crate::job::begin(&app, "되돌리는 중", 0);
        let mover = inner.mover.as_ref().ok_or("DB가 열려 있지 않습니다")?;
        let Some(report) = mover.undo_last().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        reindex_undo(
            mover.store(),
            &report,
            &IndexOptions::from_config(&inner.cfg),
        );
        for (from, to) in &report.restored {
            watch::emit_activity(&app, "info", to, format!("되돌림 ← {}", s(from)));
        }
        Ok(Some(UndoDto::from(&report)))
    })
    .await
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle, start: Option<String>) -> CmdResult<Option<String>> {
    blocking(move || {
        let mut dialog = app.dialog().file();
        if let Some(dir) = start.map(PathBuf::from).filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        Ok(dialog
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| s(&p)))
    })
    .await
}

/// (0.11.2) Pick a plan file (`.json`).
#[tauri::command]
pub async fn pick_plan_file(app: AppHandle) -> CmdResult<Option<String>> {
    blocking(move || {
        Ok(app
            .dialog()
            .file()
            .add_filter("Tidy 제안 파일", &["json"])
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| s(&p)))
    })
    .await
}

/// Whether a folder looks like a network share (UNC, remote drive, SMB/NFS
/// mount) — the default "종류" when the user adds a folder.
#[tauri::command]
pub async fn is_network_path(path: String) -> CmdResult<bool> {
    blocking(move || Ok(tidy_core::paths::looks_like_network(Path::new(&path)))).await
}

// ── settings ────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WatchDto {
    pub path: String,
    /// (M13) Display name; null/"" = default (UI works it out).
    #[serde(default)]
    pub alias: Option<String>,
    /// "local" | "network"
    pub kind: String,
    pub recursive: bool,
    pub index_content: bool,
    pub poll_interval_s: Option<u64>,
    /// Network folders: polling only, no OS events.
    #[serde(default)]
    pub poll_only: bool,
    /// "HH:MM-HH:MM": background body-text indexing only in this window.
    #[serde(default)]
    pub content_index_window: Option<String>,
    /// "in_place" | "collect" (M8).
    #[serde(default = "in_place")]
    pub mode: String,
    /// `collect`: folder the category folders go under.
    #[serde(default)]
    pub organize_root: Option<String>,
    /// Sub-folders left alone (SPEC §14.5).
    #[serde(default)]
    pub exclude: Vec<String>,
}

fn in_place() -> String {
    "in_place".into()
}

impl From<&WatchRoot> for WatchDto {
    fn from(w: &WatchRoot) -> Self {
        WatchDto {
            path: s(&w.path),
            alias: w.alias.clone(),
            kind: match w.kind {
                RootKind::Local => "local".into(),
                RootKind::Network => "network".into(),
            },
            recursive: w.recursive,
            index_content: w.index_content,
            poll_interval_s: w.poll_interval_s,
            poll_only: w.poll_only,
            content_index_window: w.content_index_window.clone(),
            mode: w.mode.as_str().into(),
            organize_root: w.organize_root.as_deref().map(s),
            exclude: w.exclude.iter().map(|p| s(p)).collect(),
        }
    }
}

/// Validate the settings screen's / wizard's folder rows.
pub fn watches_from_dtos(rows: &[WatchDto]) -> CmdResult<Vec<WatchRoot>> {
    let mut watches = Vec::new();
    for w in rows {
        let path = w.path.trim();
        if path.is_empty() {
            continue;
        }
        let network = w.kind == "network";
        let window = w
            .content_index_window
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(win) = &window {
            TimeWindow::parse(win).map_err(|e| format!("{path}: 본문 인덱싱 시간대 — {e}"))?;
        }
        let mode = match w.mode.as_str() {
            "collect" => OrganizeMode::Collect,
            _ => OrganizeMode::InPlace,
        };
        let organize_root = w
            .organize_root
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(|r| tidy_core::config::expand_home(Path::new(r)));
        if mode == OrganizeMode::Collect && organize_root.is_none() {
            return Err(format!(
                "{path}: '지정 위치로 모으기'는 기준 폴더를 골라야 합니다"
            ));
        }
        let root = tidy_core::config::expand_home(Path::new(path));
        let mut exclude: Vec<PathBuf> = Vec::new();
        for e in w.exclude.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
            let x = tidy_core::config::expand_home(Path::new(e));
            let x = if x.is_relative() { root.join(x) } else { x };
            if !x.starts_with(&root) {
                return Err(format!(
                    "{path}: 제외 폴더 {}는 이 감시 폴더 안에 있어야 합니다",
                    x.display()
                ));
            }
            if x == root {
                return Err(format!("{path}: 감시 폴더 자체를 제외할 수는 없습니다"));
            }
            if !exclude.contains(&x) {
                exclude.push(x);
            }
        }
        watches.push(WatchRoot {
            path: root,
            alias: w
                .alias
                .as_deref()
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(str::to_string),
            kind: if network {
                RootKind::Network
            } else {
                RootKind::Local
            },
            recursive: w.recursive,
            index_content: w.index_content,
            poll_interval_s: w.poll_interval_s.filter(|s| *s > 0),
            content_index_window: window.filter(|_| network),
            poll_only: network && w.poll_only,
            mode,
            organize_root: organize_root.filter(|_| mode == OrganizeMode::Collect),
            exclude,
        });
    }
    Ok(watches)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDto {
    pub config_path: String,
    pub watches: Vec<WatchDto>,
    pub rules_path: String,
    pub rules_text: String,
    pub rules_exists: bool,
    pub db_path: String,
    pub db_path_custom: Option<String>,
    pub db_path_default: String,
    pub quiet_mode: bool,
    pub hotkey: String,
    /// `general.start_on_login` and the OS login item state.
    pub autostart: autostart::AutostartDto,
    /// (M11) Daily background update check.
    pub check_updates: bool,
    /// Shortcut files stay put.
    pub keep_shortcuts: bool,
    /// (M14) `[mover] duplicate_policy`: skip | rename | replace.
    pub duplicate_policy: tidy_core::config::DuplicatePolicy,
}

/// Shown when there is no rules.toml yet: explanations only, no rules
/// (SPEC §14.1 — example rules are never applied without being picked).
pub const RULES_HEADER: &str = "\
# Tidy 규칙 (위에서부터 검사하고 처음 맞는 규칙 하나만 적용)
# 목적지(dest)가 상대 경로이거나 {root}로 시작하면 감시 폴더의 정리 방식을 따릅니다:
# 이 폴더 안에서 정리(in_place) / 지정 위치로 모으기(collect, organize_root 아래).
# 예시와 모든 키: rules.example.toml

";

#[tauri::command]
pub async fn get_settings(app: AppHandle) -> CmdResult<SettingsDto> {
    blocking(move || {
        let state = app.state::<AppState>();
        let cfg = state.config();
        let rules_exists = cfg.classify.rules.is_file();
        let rules_text = if rules_exists {
            std::fs::read_to_string(&cfg.classify.rules).map_err(|e| e.to_string())?
        } else {
            RULES_HEADER.to_string()
        };
        Ok(SettingsDto {
            config_path: s(&state.config_path),
            watches: cfg.watches.iter().map(WatchDto::from).collect(),
            rules_path: s(&cfg.classify.rules),
            rules_text,
            rules_exists,
            db_path: s(&cfg.store.db_path()),
            db_path_custom: cfg.store.path.as_deref().map(s),
            db_path_default: s(&tidy_core::config::Store::default_db_path()),
            quiet_mode: cfg.general.quiet_mode,
            hotkey: cfg.general.hotkey.clone(),
            autostart: autostart::state(&app, cfg.general.start_on_login),
            check_updates: cfg.general.check_updates,
            keep_shortcuts: cfg.general.keep_shortcuts,
            duplicate_policy: cfg.mover.duplicate_policy,
        })
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesCheckDto {
    pub ok: bool,
    pub rules: Vec<String>,
    pub error: Option<String>,
}

#[tauri::command]
pub async fn check_rules(text: String) -> CmdResult<RulesCheckDto> {
    Ok(match RuleSet::from_toml(&text) {
        Ok(rs) => RulesCheckDto {
            ok: true,
            rules: rs.rules().iter().map(|r| r.name.clone()).collect(),
            error: None,
        },
        Err(e) => RulesCheckDto {
            ok: false,
            rules: Vec::new(),
            error: Some(e.to_string()),
        },
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSettingsArgs {
    pub watches: Vec<WatchDto>,
    pub db_path_custom: Option<String>,
    pub quiet_mode: bool,
    pub hotkey: String,
    pub rules_text: String,
    #[serde(default = "default_true")]
    pub start_on_login: bool,
    /// (M11) `[general] check_updates`.
    #[serde(default = "default_true")]
    pub check_updates: bool,
    #[serde(default = "default_true")]
    pub keep_shortcuts: bool,
    /// (M14) `[mover] duplicate_policy` (absent = unchanged).
    #[serde(default)]
    pub duplicate_policy: Option<tidy_core::config::DuplicatePolicy>,
}

fn default_true() -> bool {
    true
}

/// Validate, write config.toml (comments kept) and rules.toml, then reload:
/// reopen the DB, re-register the hotkey, restart watching, re-index.
#[tauri::command]
pub async fn save_settings(app: AppHandle, args: SaveSettingsArgs) -> CmdResult<StatusDto> {
    blocking(move || {
        RuleSet::from_toml(&args.rules_text).map_err(|e| format!("규칙 오류: {e}"))?;
        let watches = watches_from_dtos(&args.watches)?;
        let hotkey = if args.hotkey.trim().is_empty() {
            tidy_core::config::General::default().hotkey
        } else {
            args.hotkey.trim().to_string()
        };
        let state = app.state::<AppState>();
        let patch = SettingsPatch {
            watches,
            store_path: args
                .db_path_custom
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(PathBuf::from),
            quiet_mode: args.quiet_mode,
            hotkey: hotkey.clone(),
            start_on_login: args.start_on_login,
            // Configuring folders here by hand is an explicit setup (SPEC §14.1).
            onboarded: (!args.watches.is_empty()).then_some(true),
            check_updates: args.check_updates,
            keep_shortcuts: args.keep_shortcuts,
            duplicate_policy: args.duplicate_policy,
        };
        write_settings(&state.config_path, &patch).map_err(|e| e.to_string())?;
        // Rules path comes from the (re)loaded config.
        state.reload();
        let rules_path = state.config().classify.rules;
        RuleSet::save_text(&rules_path, &args.rules_text).map_err(|e| e.to_string())?;
        state.clear_error();
        if state.lock_inner().hotkey.as_deref() != Some(hotkey.as_str()) {
            windows::register_hotkey(&app, &hotkey);
        }
        let auto = autostart::sync(&app, args.start_on_login);
        if let Some(e) = auto.error {
            state.set_error(e);
        }
        watch::restart(&app);
        watch::spawn_index(&app);
        watch::pending_changed(&app, false);
        semantic::restart_embed(&app);
        crate::vision::restart(&app);
        Ok(status(&app))
    })
    .await
}

// ── AI settings, key, test ──────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AiSettingsDto {
    pub enabled: bool,
    pub active_profile: String,
    /// All profile names in the config (for the profile picker).
    #[serde(default)]
    pub profiles: Vec<String>,
    /// "anthropic" | "openai" | "ollama" | "" (none)
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub key_ref: String,
    pub effort: String,
    pub auto_threshold: f64,
    pub send_content: bool,
    /// Whether a key is stored in the OS keychain under `key_ref`
    /// (the key itself never leaves the backend).
    #[serde(default)]
    pub key_stored: bool,
    /// Embedding model (semantic search): "openai" | "ollama" | "" (none).
    #[serde(default)]
    pub embed_provider: String,
    #[serde(default)]
    pub embed_model: String,
    #[serde(default)]
    pub embed_base_url: String,
    #[serde(default)]
    pub embed_key_ref: String,
    #[serde(default)]
    pub embed_key_stored: bool,
    /// Where keys go on this machine (e.g. "Secret Service(GNOME 키링/KWallet)").
    #[serde(default)]
    pub key_store: String,
    /// Remembered settings per classify provider ("anthropic" → …), so
    /// switching the provider back restores them.
    #[serde(default)]
    pub saved: std::collections::BTreeMap<String, ProviderSlotDto>,
    /// Same for the embedding provider.
    #[serde(default)]
    pub embed_saved: std::collections::BTreeMap<String, ProviderSlotDto>,
}

/// One remembered provider entry of the AI settings screen.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSlotDto {
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub key_ref: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub key_stored: bool,
}

fn provider_kind(name: &str) -> Option<ProviderKind> {
    match name {
        "anthropic" => Some(ProviderKind::Anthropic),
        "openai" => Some(ProviderKind::Openai),
        "ollama" => Some(ProviderKind::Ollama),
        _ => None,
    }
}

fn slots(
    saved: &std::collections::BTreeMap<String, ProviderConfig>,
    current: Option<&ProviderConfig>,
) -> std::collections::BTreeMap<String, ProviderSlotDto> {
    saved
        .values()
        .chain(current)
        .map(|pc| {
            let key_ref = pc.key_ref.clone().unwrap_or_default();
            (
                pc.provider.as_str().to_string(),
                ProviderSlotDto {
                    model: pc.model.clone(),
                    base_url: pc.base_url.clone().unwrap_or_default(),
                    key_stored: !key_ref.is_empty() && tidy_core::ai::keys::has_key(&key_ref),
                    key_ref,
                    effort: pc.effort.clone().unwrap_or_default(),
                },
            )
        })
        .collect()
}

/// Remembered entries back to config form (empty models dropped).
fn slot_configs(
    slots: &std::collections::BTreeMap<String, ProviderSlotDto>,
) -> std::collections::BTreeMap<String, ProviderConfig> {
    slots
        .iter()
        .filter_map(|(name, s)| {
            let kind = provider_kind(name)?;
            let trimmed = |v: &str| Some(v.trim().to_string()).filter(|v| !v.is_empty());
            Some((
                name.clone(),
                ProviderConfig {
                    provider: kind,
                    model: trimmed(&s.model)?,
                    key_ref: trimmed(&s.key_ref),
                    base_url: trimmed(&s.base_url),
                    effort: trimmed(&s.effort),
                },
            ))
        })
        .collect()
}

fn ai_settings(cfg: &tidy_core::Config) -> AiSettingsDto {
    let pc = cfg.ai.active().and_then(|p| p.classify.clone());
    let ec = cfg.ai.active().and_then(|p| p.embed.clone());
    let embed_key_ref = ec
        .as_ref()
        .and_then(|p| p.key_ref.clone())
        .unwrap_or_default();
    let key_ref = pc
        .as_ref()
        .and_then(|p| p.key_ref.clone())
        .unwrap_or_default();
    AiSettingsDto {
        enabled: cfg.ai.enabled,
        active_profile: cfg.ai.active_profile.clone(),
        profiles: cfg.ai.profiles.keys().cloned().collect(),
        provider: pc
            .as_ref()
            .map(|p| p.provider.as_str().to_string())
            .unwrap_or_default(),
        model: pc.as_ref().map(|p| p.model.clone()).unwrap_or_default(),
        base_url: pc
            .as_ref()
            .and_then(|p| p.base_url.clone())
            .unwrap_or_default(),
        key_stored: !key_ref.is_empty() && tidy_core::ai::keys::has_key(&key_ref),
        key_ref,
        effort: pc.and_then(|p| p.effort).unwrap_or_default(),
        auto_threshold: cfg.ai.auto_threshold,
        send_content: cfg.ai.send_content,
        embed_provider: ec
            .as_ref()
            .map(|p| p.provider.as_str().to_string())
            .unwrap_or_default(),
        embed_model: ec.as_ref().map(|p| p.model.clone()).unwrap_or_default(),
        embed_base_url: ec
            .as_ref()
            .and_then(|p| p.base_url.clone())
            .unwrap_or_default(),
        embed_key_stored: !embed_key_ref.is_empty() && tidy_core::ai::keys::has_key(&embed_key_ref),
        embed_key_ref,
        key_store: tidy_core::ai::keys::store_name().to_string(),
        saved: cfg
            .ai
            .active()
            .map(|p| slots(&p.saved, p.classify.as_ref()))
            .unwrap_or_default(),
        embed_saved: cfg
            .ai
            .active()
            .map(|p| slots(&p.embed_saved, p.embed.as_ref()))
            .unwrap_or_default(),
    }
}

#[tauri::command]
pub async fn get_ai_settings(app: AppHandle) -> CmdResult<AiSettingsDto> {
    blocking(move || Ok(ai_settings(&app.state::<AppState>().config()))).await
}

/// Save `[ai]` (comments kept). An `apiKey` goes to the OS keychain only.
#[tauri::command]
pub async fn save_ai_settings(
    app: AppHandle,
    settings: AiSettingsDto,
    api_key: Option<String>,
    embed_api_key: Option<String>,
) -> CmdResult<AiSettingsDto> {
    blocking(move || {
        let provider = match settings.provider.as_str() {
            "" => None,
            other => Some(provider_kind(other).ok_or(format!("알 수 없는 제공자: {other}"))?),
        };
        let classify = match provider {
            Some(kind) => {
                if settings.model.trim().is_empty() {
                    return Err("모델 이름을 입력하세요".into());
                }
                let key_ref = settings.key_ref.trim().to_string();
                if kind == ProviderKind::Anthropic && key_ref.is_empty() {
                    return Err(
                        "Anthropic은 키 이름(key_ref)이 필요합니다 (예: tidy/anthropic)".into(),
                    );
                }
                Some(ProviderConfig {
                    provider: kind,
                    model: settings.model.trim().to_string(),
                    key_ref: (!key_ref.is_empty()).then_some(key_ref),
                    base_url: Some(settings.base_url.trim().to_string()).filter(|u| !u.is_empty()),
                    effort: Some(settings.effort.trim().to_string()).filter(|e| !e.is_empty()),
                })
            }
            None => None,
        };
        let embed = match settings.embed_provider.as_str() {
            "" => None,
            "anthropic" => {
                return Err(
                    "Anthropic에는 임베딩 API가 없습니다 — OpenAI 호환 또는 Ollama를 고르세요"
                        .into(),
                )
            }
            p @ ("openai" | "ollama") => {
                if settings.embed_model.trim().is_empty() {
                    return Err("임베딩 모델 이름을 입력하세요".into());
                }
                let key_ref = settings.embed_key_ref.trim().to_string();
                Some(ProviderConfig {
                    provider: if p == "openai" {
                        ProviderKind::Openai
                    } else {
                        ProviderKind::Ollama
                    },
                    model: settings.embed_model.trim().to_string(),
                    key_ref: (!key_ref.is_empty()).then_some(key_ref),
                    base_url: Some(settings.embed_base_url.trim().to_string())
                        .filter(|u| !u.is_empty()),
                    effort: None,
                })
            }
            other => return Err(format!("알 수 없는 임베딩 제공자: {other}")),
        };
        for (key, r) in [
            (
                &api_key,
                classify.as_ref().and_then(|c| c.key_ref.as_deref()),
            ),
            (
                &embed_api_key,
                embed.as_ref().and_then(|c| c.key_ref.as_deref()),
            ),
        ] {
            if let (Some(key), Some(r)) = (key.as_deref().filter(|k| !k.trim().is_empty()), r) {
                tidy_core::ai::keys::set_key(r, key).map_err(|e| e.to_string())?;
            }
        }
        let profile = if settings.active_profile.trim().is_empty() {
            "default".to_string()
        } else {
            settings.active_profile.trim().to_string()
        };
        let state = app.state::<AppState>();
        write_ai_settings(
            &state.config_path,
            &AiPatch {
                enabled: settings.enabled,
                active_profile: profile,
                auto_threshold: settings.auto_threshold.clamp(0.0, 1.0),
                send_content: settings.send_content,
                classify,
                embed,
                saved: slot_configs(&settings.saved),
                embed_saved: slot_configs(&settings.embed_saved)
                    .into_iter()
                    .filter(|(_, pc)| pc.provider != ProviderKind::Anthropic)
                    .collect(),
            },
        )
        .map_err(|e| e.to_string())?;
        state.reload();
        watch::restart(&app);
        semantic::restart_embed(&app);
        crate::vision::restart(&app);
        Ok(ai_settings(&state.config()))
    })
    .await
}

#[tauri::command]
pub async fn delete_api_key(app: AppHandle, key_ref: String) -> CmdResult<AiSettingsDto> {
    blocking(move || {
        tidy_core::ai::keys::delete_key(&key_ref).map_err(|e| e.to_string())?;
        Ok(ai_settings(&app.state::<AppState>().config()))
    })
    .await
}

/// Whether the OS keychain has a key under `key_ref` (shown next to the
/// key name after switching providers or editing the name).
#[tauri::command]
pub async fn api_key_stored(key_ref: String) -> CmdResult<bool> {
    blocking(move || {
        let r = key_ref.trim();
        Ok(!r.is_empty() && tidy_core::ai::keys::has_key(r))
    })
    .await
}

/// One tiny request to the classify model with the saved settings
/// ("AI 연결 테스트").
#[tauri::command]
pub async fn test_ai(app: AppHandle) -> CmdResult<String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let cfg = state.config();
        if !cfg.ai.enabled {
            return Err("AI 사용이 꺼져 있습니다".into());
        }
        let rules = RuleSet::load(&cfg.classify.rules).unwrap_or_default();
        let ai = AiClassifier::from_config(&cfg, &rules).map_err(|e| e.to_string())?;
        // Own connection: the UI's shared one must not be held during a
        // network call of up to `ai.timeout_secs`.
        let store =
            tidy_core::store::Store::open(&cfg.store.db_path()).map_err(|e| e.to_string())?;
        ai.test_connection(&store)
            .map(|m| format!("연결됨: {} / {m}", ai.provider_name()))
            .map_err(|e| e.to_string())
    })
    .await
}

/// One tiny request to the embedding model with the saved settings
/// ("의미검색 연결 테스트").
#[tauri::command]
pub async fn test_embed(app: AppHandle) -> CmdResult<String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let cfg = state.config();
        if !cfg.ai.enabled {
            return Err(
                "AI 사용이 꺼져 있습니다 — 의미검색 모델도 AI 사용을 켜야 동작합니다".into(),
            );
        }
        if !cfg.search.semantic {
            return Err("의미검색이 꺼져 있습니다 ([search] semantic = false)".into());
        }
        let sem = tidy_core::search::SemanticSearch::from_config(&cfg).map_err(|e| match e {
            tidy_core::ai::AiError::NoEmbedModel(_) => {
                "의미검색 모델이 설정되지 않았습니다".to_string()
            }
            e => e.to_string(),
        })?;
        let store =
            tidy_core::store::Store::open(&cfg.store.db_path()).map_err(|e| e.to_string())?;
        sem.test_connection(&store)
            .map(|dim| format!("연결됨: {} ({dim}차원 벡터)", sem.model_key()))
            .map_err(|e| e.to_string())
    })
    .await
}

// ── learner ─────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnDto {
    pub key: String,
    pub rule_name: String,
    pub count: u32,
    pub examples: Vec<String>,
    pub dest: String,
    pub rule_toml: String,
}

#[tauri::command]
pub async fn list_learn(app: AppHandle) -> CmdResult<Vec<LearnDto>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let cfg = state.config();
        let rules = RuleSet::load(&cfg.classify.rules).unwrap_or_default();
        let reader = state.reader();
        let store = reader.as_ref().ok_or("DB가 열려 있지 않습니다")?;
        Ok(
            learner::suggestions(store, &rules, cfg.classify.learn_threshold)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|s| LearnDto {
                    dest: s.dest.display().to_string(),
                    key: s.key,
                    rule_name: s.rule_name,
                    count: s.count,
                    examples: s.examples,
                    rule_toml: s.rule_toml,
                })
                .collect(),
        )
    })
    .await
}

/// Add the learned rule to rules.toml and restart watching with it.
#[tauri::command]
pub async fn accept_learn(app: AppHandle, key: String) -> CmdResult<()> {
    blocking(move || {
        let state = app.state::<AppState>();
        let cfg = state.config();
        {
            let inner = state.lock_inner();
            let mover = inner.mover.as_ref().ok_or("DB가 열려 있지 않습니다")?;
            learner::accept(
                mover.store(),
                &cfg.classify.rules,
                cfg.classify.learn_threshold,
                &key,
            )
            .map_err(|e| e.to_string())?;
        }
        watch::emit_activity(
            &app,
            "info",
            &cfg.classify.rules,
            "학습한 규칙을 추가했습니다".into(),
        );
        watch::restart(&app);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn dismiss_learn(app: AppHandle, key: String) -> CmdResult<()> {
    blocking(move || {
        let state = app.state::<AppState>();
        let inner = state.lock_inner();
        let mover = inner.mover.as_ref().ok_or("DB가 열려 있지 않습니다")?;
        learner::dismiss(mover.store(), &key).map_err(|e| e.to_string())
    })
    .await
}
