//! Process-wide app state. The watch loop runs on its own thread with its
//! own database connection; UI commands use `Inner::mover` (a second
//! connection) and share `expected` so moves made from the confirm popup
//! are not picked up by the watcher as new files.
//!
//! Reading never waits for `inner`: a plan applied from the UI holds it for
//! as long as the moves take (minutes for thousands of files). Search and
//! the other read-only screens (status, queue, history, today) read the
//! config from `cfg_view` and the database through their own connection
//! (`read_store`, WAL lets it read while the mover writes). A long job shows
//! itself in `job` (0.18.1).
//!
//! Search has a connection of its own (`search_store`, 0.19.1): a search
//! never queues behind another screen's read, a newer search or [중단]
//! interrupts the one still running, and none runs past
//! [`SEARCH_TIME_LIMIT`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tidy_core::config::Config;
use tidy_core::mover::{ExpectedMoves, Mover};
use tidy_core::store::{InterruptHandle, Store, StoreError};

/// A search running longer than this stops with a hint to narrow it.
pub const SEARCH_TIME_LIMIT: Duration = Duration::from_secs(20);

pub struct AppState {
    pub config_path: PathBuf,
    pub inner: Mutex<Inner>,
    /// Copy of `Inner::cfg`, readable while `inner` is held by a long job.
    cfg_view: RwLock<Config>,
    /// Read-only use: the screens' own database connection (`None` = no DB).
    pub read_store: Mutex<Option<Store>>,
    /// The search window's own connection (`None` = no DB).
    pub search_store: Mutex<Option<Store>>,
    /// Interrupts the query running on `search_store`.
    search_stop: Mutex<Option<InterruptHandle>>,
    /// (0.21.2) Gone files the last word search dropped from the index.
    pub search_pruned: std::sync::atomic::AtomicUsize,
    /// The long job holding `inner` now (apply / undo…), for the windows.
    pub job: Mutex<Option<crate::job::JobDto>>,
    pub expected: Arc<ExpectedMoves>,
    pub watch: Mutex<Option<WatchHandle>>,
    pub paused: AtomicBool,
    pub indexing: AtomicBool,
    pub last_error: Mutex<Option<String>>,
    /// Hotkey registration failure; kept apart from `last_error` because the
    /// watch loop clears that one on every (re)start.
    pub hotkey_error: Mutex<Option<String>>,
    /// AI step as reported by the running watch loop: Ok("provider / model")
    /// or why it is off. `None` = AI not enabled in the config.
    pub ai_state: Mutex<Option<Result<String, String>>>,
    /// Watch folders currently unreachable (network shares), as reported
    /// by the watch loop.
    pub offline: Mutex<Vec<PathBuf>>,
    /// "provider / model" of the running classifier, to show again when
    /// the AI recovers after being unavailable.
    pub ai_desc: Mutex<Option<String>>,
    /// Semantic search for the current config (M7).
    pub semantic: Mutex<crate::semantic::Slot>,
}

pub struct Inner {
    pub cfg: Config,
    /// `None` when the database could not be opened (see `last_error`).
    pub mover: Option<Mover>,
    /// Hotkey currently registered (to unregister on change).
    pub hotkey: Option<String>,
}

pub struct WatchHandle {
    pub stop: Arc<AtomicBool>,
    pub thread: JoinHandle<()>,
}

impl AppState {
    pub fn new(config_path: PathBuf) -> Self {
        let expected = ExpectedMoves::new();
        let state = Self {
            config_path,
            inner: Mutex::new(Inner {
                cfg: Config::default(),
                mover: None,
                hotkey: None,
            }),
            cfg_view: RwLock::new(Config::default()),
            read_store: Mutex::new(None),
            search_store: Mutex::new(None),
            search_stop: Mutex::new(None),
            search_pruned: std::sync::atomic::AtomicUsize::new(0),
            job: Mutex::new(None),
            expected,
            watch: Mutex::new(None),
            paused: AtomicBool::new(false),
            indexing: AtomicBool::new(false),
            last_error: Mutex::new(None),
            hotkey_error: Mutex::new(None),
            ai_state: Mutex::new(None),
            offline: Mutex::new(Vec::new()),
            ai_desc: Mutex::new(None),
            semantic: Mutex::new(Default::default()),
        };
        state.reload();
        state
    }

    /// (Re)load `config.toml` and reopen the UI database connection.
    pub fn reload(&self) {
        let cfg = load_config(&self.config_path);
        let mover = match &cfg {
            Ok(c) => match Store::open(&c.store.db_path()) {
                Ok(store) => Some(
                    Mover::new(store, c.mover.duplicate_policy)
                        .with_expected(Arc::clone(&self.expected))
                        .with_progress(crate::watch::progress_fn()),
                ),
                Err(e) => {
                    self.set_error(format!("DB를 열 수 없습니다: {e}"));
                    None
                }
            },
            Err(e) => {
                self.set_error(format!("설정 파일 오류: {e}"));
                None
            }
        };
        if let Ok(c) = &cfg {
            tidy_core::netio::network_io().set_limit(usize::from(c.mover.nas_concurrency));
        }
        let cfg = cfg.unwrap_or_else(|_| default_config(&self.config_path));
        // Built outside the `inner` lock: reading the API key may talk to
        // the keychain over D-Bus.
        let (handle, off) = crate::semantic::build(&cfg);
        {
            let mut slot = self.semantic.lock().unwrap_or_else(|e| e.into_inner());
            slot.handle = handle;
            slot.off = off;
        }
        let open = || {
            mover
                .as_ref()
                .and_then(|_| Store::open(&cfg.store.db_path()).ok())
        };
        let read = open();
        *self.read_store.lock().unwrap_or_else(|e| e.into_inner()) = read;
        // Stop a search still running on the old connection first, or the
        // swap below would wait for it.
        self.stop_search();
        let search = open();
        *self.search_stop.lock().unwrap_or_else(|e| e.into_inner()) =
            search.as_ref().map(Store::interrupt_handle);
        *self.search_store.lock().unwrap_or_else(|e| e.into_inner()) = search;
        *self.cfg_view.write().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
        let mut inner = self.lock_inner();
        inner.cfg = cfg;
        inner.mover = mover;
    }

    /// Change the config in memory (both copies) without a full reload.
    pub fn update_config(&self, f: impl Fn(&mut Config)) {
        f(&mut self.cfg_view.write().unwrap_or_else(|e| e.into_inner()));
        f(&mut self.lock_inner().cfg);
    }

    pub fn lock_inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The read-only connection (never waits for a long job). Hold it only
    /// for reads.
    pub fn reader(&self) -> MutexGuard<'_, Option<Store>> {
        self.read_store.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stop the search running now, if any ([중단], Esc, closing the window).
    pub fn stop_search(&self) {
        if let Some(h) = self
            .search_stop
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            h.interrupt();
        }
    }

    /// Run `f` on the search connection, within [`SEARCH_TIME_LIMIT`].
    /// `replace`: a newer query first stops the search still running (it
    /// would only make this one wait; its answer is dropped anyway).
    pub fn with_search<T>(
        &self,
        replace: bool,
        f: impl FnOnce(&Store) -> Result<T, StoreError>,
    ) -> Result<T, String> {
        if replace {
            self.stop_search();
        }
        let guard = self.search_store.lock().unwrap_or_else(|e| e.into_inner());
        let store = guard.as_ref().ok_or("DB가 열려 있지 않습니다")?;
        let started = Instant::now();
        let _ = store.set_deadline(Some(started + SEARCH_TIME_LIMIT));
        let out = f(store);
        let _ = store.set_deadline(None);
        out.map_err(|e| {
            if !e.is_interrupted() {
                e.to_string()
            } else if started.elapsed() >= SEARCH_TIME_LIMIT {
                tracing::warn!("검색이 {}초를 넘어 멈춤", SEARCH_TIME_LIMIT.as_secs());
                format!(
                    "검색이 {}초를 넘어 멈췄습니다 — 낱말을 더 붙이거나 ext:pdf · in:폴더로 좁혀 보세요",
                    SEARCH_TIME_LIMIT.as_secs()
                )
            } else {
                "검색을 멈췄습니다".into()
            }
        })
    }

    /// The current config. Does not wait for `inner` (a long apply).
    pub fn config(&self) -> Config {
        self.cfg_view
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_error(&self, msg: String) {
        tracing::warn!("{msg}");
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg);
    }

    pub fn clear_error(&self) {
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn set_hotkey_error(&self, msg: Option<String>) {
        if let Some(m) = &msg {
            tracing::warn!("{m}");
        }
        *self.hotkey_error.lock().unwrap_or_else(|e| e.into_inner()) = msg;
    }

    /// What the status bar shows: the watch/DB error, else the hotkey error.
    pub fn last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .or_else(|| {
                self.hotkey_error
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            })
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

/// `--config <path>` argument, then `TIDY_CONFIG`, then the platform
/// default (`%APPDATA%\tidy\config.toml` on Windows).
pub fn config_path_from_env() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--config" {
            if let Some(p) = args.next() {
                return PathBuf::from(p);
            }
        } else if let Some(p) = a.strip_prefix("--config=") {
            return PathBuf::from(p);
        }
    }
    if let Some(p) = std::env::var_os("TIDY_CONFIG") {
        return PathBuf::from(p);
    }
    Config::default_path().unwrap_or_else(|| PathBuf::from("config.toml"))
}

fn load_config(path: &Path) -> Result<Config, tidy_core::config::ConfigError> {
    if path.exists() {
        Config::load(path)
    } else {
        Ok(default_config(path))
    }
}

/// Defaults with relative paths (rules.toml) resolved next to `path`.
/// A missing config means no watch folders: nothing moves until the user
/// configures folders in Settings.
fn default_config(path: &Path) -> Config {
    let mut c = Config::default();
    c.resolve_relative(path.parent().unwrap_or_else(|| Path::new("")));
    c
}
