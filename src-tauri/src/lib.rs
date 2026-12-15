//! Floating Lyric — backend Tauri.

pub mod clean;
pub mod lrclib;
pub mod media;
pub mod store;

use media::MediaPayload;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use store::{LookupOutcome, LyricStore, TrackQuery, TrackSettings};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const OVERLAY: &str = "overlay";
const EDITOR: &str = "editor";

/// Mode romaji untuk lirik Jepang.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RomajiMode {
    /// Tidak ada romaji.
    #[default]
    Off,
    /// Teks Jepang + romaji di bawahnya.
    Below,
    /// Hanya romaji (teks Jepang diganti).
    Only,
}

impl RomajiMode {
    fn next(self) -> Self {
        match self {
            Self::Off => Self::Below,
            Self::Below => Self::Only,
            Self::Only => Self::Off,
        }
    }
}

/// Setting global aplikasi (disimpan di `config.json` di folder app data).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AppConfig {
    romaji_mode: RomajiMode,
}

impl AppConfig {
    fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(path, serde_json::to_string_pretty(self).unwrap_or_default())
    }
}

struct RomajiItems {
    off: CheckMenuItem<Wry>,
    below: CheckMenuItem<Wry>,
    only: CheckMenuItem<Wry>,
}

struct AppState {
    store: LyricStore,
    client: lrclib::LrcLibClient,
    media: Mutex<Option<MediaPayload>>,
    media_error: Mutex<Option<String>>,
    locked: Mutex<bool>,
    lock_item: Mutex<Option<CheckMenuItem<Wry>>>,
    config: Mutex<AppConfig>,
    config_path: std::path::PathBuf,
    romaji_items: Mutex<Option<RomajiItems>>,
}

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---------------------------------------------------------------- commands

#[tauri::command]
fn get_media_state(state: tauri::State<'_, AppState>) -> Option<MediaPayload> {
    state.media.lock().ok().and_then(|m| m.clone())
}

/// Pesan error terakhir dari pembaca media (mis. izin ditolak), `None` jika normal.
#[tauri::command]
fn get_media_error(state: tauri::State<'_, AppState>) -> Option<String> {
    state.media_error.lock().ok().and_then(|m| m.clone())
}

#[tauri::command]
async fn lookup_lyrics(
    state: tauri::State<'_, AppState>,
    query: TrackQuery,
    force_online: bool,
) -> CmdResult<LookupOutcome> {
    state
        .store
        .lookup(&query, &state.client, force_online)
        .await
}

/// Cari teks lirik online tanpa menyimpan (dipakai editor untuk pencarian manual).
#[tauri::command]
async fn search_online(
    state: tauri::State<'_, AppState>,
    query: TrackQuery,
) -> CmdResult<Option<String>> {
    Ok(state
        .client
        .fetch_track(&query)
        .await?
        .and_then(|f| f.best_text()))
}

/// Pencarian manual: daftar hasil LRCLIB yang bisa dipilih pengguna.
#[tauri::command]
async fn search_candidates(
    state: tauri::State<'_, AppState>,
    artist: String,
    title: String,
    duration_ms: Option<u64>,
) -> CmdResult<Vec<lrclib::SearchCandidate>> {
    state
        .client
        .search_candidates(&artist, &title, duration_ms)
        .await
}

/// Pakai lirik hasil pencarian manual untuk lagu `query` (disimpan sebagai versi online).
#[tauri::command]
fn use_online_lyrics(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    query: TrackQuery,
    text: String,
) -> CmdResult<store::LyricsResult> {
    let r = state.store.save_chosen(&query, &text).map_err(err)?;
    let _ = app.emit("lyrics-changed", &query);
    Ok(r)
}

/// Buka editor dan langsung tampilkan pencarian lirik untuk lagu yang diputar.
#[tauri::command]
fn open_search(app: AppHandle) -> CmdResult<()> {
    if app.get_webview_window(EDITOR).is_some() {
        show_editor(&app)?;
        let _ = app.emit_to(EDITOR, "open-search", ());
        Ok(())
    } else {
        build_editor(&app, "index.html#editor-search")
    }
}

#[tauri::command]
fn save_custom_lyrics(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    query: TrackQuery,
    text: String,
) -> CmdResult<String> {
    let p = state.store.save_custom(&query, &text).map_err(err)?;
    let _ = app.emit("lyrics-changed", &query);
    Ok(p.to_string_lossy().into_owned())
}

#[tauri::command]
fn delete_custom_lyrics(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    query: TrackQuery,
) -> CmdResult<bool> {
    let removed = state.store.delete_custom(&query).map_err(err)?;
    let _ = app.emit("lyrics-changed", &query);
    Ok(removed)
}

#[tauri::command]
fn get_track_settings(state: tauri::State<'_, AppState>, query: TrackQuery) -> TrackSettings {
    state.store.load_settings(&query)
}

#[tauri::command]
fn save_track_settings(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    query: TrackQuery,
    settings: TrackSettings,
) -> CmdResult<()> {
    state.store.save_settings(&query, &settings).map_err(err)?;
    let _ = app.emit("settings-changed", (&query, &settings));
    Ok(())
}

#[tauri::command]
fn set_locked(app: AppHandle, locked: bool) -> CmdResult<()> {
    apply_lock(&app, locked)
}

#[tauri::command]
fn get_locked(state: tauri::State<'_, AppState>) -> bool {
    state.locked.lock().map(|l| *l).unwrap_or(false)
}

#[tauri::command]
fn get_romaji_mode(state: tauri::State<'_, AppState>) -> RomajiMode {
    state
        .config
        .lock()
        .map(|c| c.romaji_mode)
        .unwrap_or_default()
}

#[tauri::command]
fn set_romaji_mode(app: AppHandle, mode: RomajiMode) -> CmdResult<()> {
    apply_romaji_mode(&app, mode)
}

#[tauri::command]
fn open_editor(app: AppHandle) -> CmdResult<()> {
    show_editor(&app)
}

#[tauri::command]
fn open_lyrics_folder(state: tauri::State<'_, AppState>) -> CmdResult<()> {
    open_path(state.store.root())
}

// ---------------------------------------------------------------- helpers

fn apply_lock(app: &AppHandle, locked: bool) -> CmdResult<()> {
    let state = app.state::<AppState>();
    if let Some(w) = app.get_webview_window(OVERLAY) {
        w.set_ignore_cursor_events(locked).map_err(err)?;
    }
    if let Ok(mut l) = state.locked.lock() {
        *l = locked;
    }
    if let Some(item) = state.lock_item.lock().ok().and_then(|i| i.clone()) {
        let _ = item.set_checked(locked);
    }
    let _ = app.emit("lock-changed", locked);
    Ok(())
}

fn apply_romaji_mode(app: &AppHandle, mode: RomajiMode) -> CmdResult<()> {
    let state = app.state::<AppState>();
    if let Ok(mut c) = state.config.lock() {
        c.romaji_mode = mode;
        c.save(&state.config_path).map_err(err)?;
    }
    if let Some(items) = state
        .romaji_items
        .lock()
        .ok()
        .as_ref()
        .and_then(|i| i.as_ref())
    {
        let _ = items.off.set_checked(mode == RomajiMode::Off);
        let _ = items.below.set_checked(mode == RomajiMode::Below);
        let _ = items.only.set_checked(mode == RomajiMode::Only);
    }
    let _ = app.emit("romaji-mode-changed", mode);
    Ok(())
}

fn cycle_romaji(app: &AppHandle) {
    let cur = app
        .state::<AppState>()
        .config
        .lock()
        .map(|c| c.romaji_mode)
        .unwrap_or_default();
    if let Err(e) = apply_romaji_mode(app, cur.next()) {
        log::error!("romaji mode: {e}");
    }
}

fn toggle_lock(app: &AppHandle) {
    let locked = app
        .state::<AppState>()
        .locked
        .lock()
        .map(|l| *l)
        .unwrap_or(false);
    if let Err(e) = apply_lock(app, !locked) {
        log::error!("toggle lock: {e}");
    }
}

fn toggle_overlay_visible(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(OVERLAY) {
        if w.is_visible().unwrap_or(true) {
            let _ = w.hide();
        } else {
            let _ = w.show();
        }
    }
}

fn show_editor(app: &AppHandle) -> CmdResult<()> {
    if let Some(w) = app.get_webview_window(EDITOR) {
        let _ = w.unminimize();
        w.show().map_err(err)?;
        w.set_focus().map_err(err)?;
        return Ok(());
    }
    build_editor(app, "index.html#editor")
}

fn build_editor(app: &AppHandle, url: &str) -> CmdResult<()> {
    WebviewWindowBuilder::new(app, EDITOR, WebviewUrl::App(url.into()))
        .title("Floating Lyric — Editor")
        .inner_size(760.0, 680.0)
        .min_inner_size(520.0, 420.0)
        .build()
        .map_err(err)?;
    Ok(())
}

fn open_path(path: &std::path::Path) -> CmdResult<()> {
    #[cfg(windows)]
    let cmd = "explorer";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let cmd = "xdg-open";
    std::process::Command::new(cmd)
        .arg(path)
        .spawn()
        .map_err(err)?;
    Ok(())
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let lock = CheckMenuItem::with_id(
        app,
        "lock",
        "Kunci overlay (click-through)",
        true,
        false,
        Some("CmdOrCtrl+Shift+L"),
    )?;
    let show = MenuItem::with_id(
        app,
        "toggle",
        "Tampilkan / sembunyikan overlay",
        true,
        Some("CmdOrCtrl+Shift+H"),
    )?;
    let editor = MenuItem::with_id(
        app,
        "editor",
        "Editor lirik…",
        true,
        Some("CmdOrCtrl+Shift+E"),
    )?;
    let folder = MenuItem::with_id(app, "folder", "Buka folder lirik", true, None::<&str>)?;
    let update = MenuItem::with_id(
        app,
        "update",
        format!("Cek update (versi {})", app.package_info().version),
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Keluar", true, None::<&str>)?;
    let mode = app
        .state::<AppState>()
        .config
        .lock()
        .map(|c| c.romaji_mode)
        .unwrap_or_default();
    let r_off = CheckMenuItem::with_id(
        app,
        "romaji-off",
        "Mati",
        true,
        mode == RomajiMode::Off,
        None::<&str>,
    )?;
    let r_below = CheckMenuItem::with_id(
        app,
        "romaji-below",
        "Jepang + romaji",
        true,
        mode == RomajiMode::Below,
        None::<&str>,
    )?;
    let r_only = CheckMenuItem::with_id(
        app,
        "romaji-only",
        "Hanya romaji",
        true,
        mode == RomajiMode::Only,
        None::<&str>,
    )?;
    let romaji = Submenu::with_items(
        app,
        "Romaji (lirik Jepang)",
        true,
        &[&r_off, &r_below, &r_only],
    )?;
    if let Ok(mut slot) = app.state::<AppState>().romaji_items.lock() {
        *slot = Some(RomajiItems {
            off: r_off.clone(),
            below: r_below.clone(),
            only: r_only.clone(),
        });
    }
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[
            &lock, &show, &romaji, &sep1, &editor, &folder, &update, &sep2, &quit,
        ],
    )?;

    if let Ok(mut slot) = app.state::<AppState>().lock_item.lock() {
        *slot = Some(lock.clone());
    }

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Floating Lyric")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "lock" => toggle_lock(app),
            "romaji-off" => {
                let _ = apply_romaji_mode(app, RomajiMode::Off);
            }
            "romaji-below" => {
                let _ = apply_romaji_mode(app, RomajiMode::Below);
            }
            "romaji-only" => {
                let _ = apply_romaji_mode(app, RomajiMode::Only);
            }
            "toggle" => toggle_overlay_visible(app),
            "editor" => {
                if let Err(e) = show_editor(app) {
                    log::error!("open editor: {e}");
                }
            }
            "folder" => {
                let _ = open_path(app.state::<AppState>().store.root());
            }
            "update" => {
                // Overlay yang menjalankan pengecekan & menampilkan hasilnya.
                if let Some(w) = app.get_webview_window(OVERLAY) {
                    let _ = w.show();
                }
                let _ = app.emit("check-update", ());
            }
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn setup_shortcuts(app: &tauri::App) -> tauri::Result<()> {
    let mods = if cfg!(target_os = "macos") {
        Modifiers::SUPER | Modifiers::SHIFT
    } else {
        Modifiers::CONTROL | Modifiers::SHIFT
    };
    let lock = Shortcut::new(Some(mods), Code::KeyL);
    let toggle = Shortcut::new(Some(mods), Code::KeyH);
    let editor = Shortcut::new(Some(mods), Code::KeyE);
    let earlier = Shortcut::new(Some(mods), Code::ArrowLeft);
    let later = Shortcut::new(Some(mods), Code::ArrowRight);
    let romaji = Shortcut::new(Some(mods), Code::KeyR);

    app.handle().plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, sc, event| {
                if event.state() != ShortcutState::Pressed {
                    return;
                }
                if sc == &lock {
                    toggle_lock(app);
                } else if sc == &toggle {
                    toggle_overlay_visible(app);
                } else if sc == &editor {
                    let _ = show_editor(app);
                } else if sc == &romaji {
                    cycle_romaji(app);
                } else if sc == &earlier {
                    let _ = app.emit("offset-nudge", -500i64);
                } else if sc == &later {
                    let _ = app.emit("offset-nudge", 500i64);
                }
            })
            .build(),
    )?;
    for sc in [lock, toggle, editor, earlier, later, romaji] {
        // Shortcut bisa saja sudah dipakai app lain: jangan sampai app gagal start.
        if let Err(e) = app.global_shortcut().register(sc) {
            log::warn!("gagal mendaftarkan shortcut {sc:?}: {e}");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- entry

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let config_path = data_dir.join("config.json");
            let config = AppConfig::load(&config_path);
            let root = data_dir.join("lyrics");
            let store = LyricStore::new(&root)?;
            let client = lrclib::LrcLibClient::new().map_err(std::io::Error::other)?;
            app.manage(AppState {
                store,
                client,
                media: Mutex::new(None),
                media_error: Mutex::new(None),
                locked: Mutex::new(false),
                lock_item: Mutex::new(None),
                config: Mutex::new(config),
                config_path,
                romaji_items: Mutex::new(None),
            });

            setup_tray(app)?;
            setup_shortcuts(app)?;

            let handle = app.handle().clone();
            let status_handle = app.handle().clone();
            media::spawn_watcher(
                media::default_provider(),
                move |payload| {
                    if let Ok(mut m) = handle.state::<AppState>().media.lock() {
                        *m = payload.clone();
                    }
                    let _ = handle.emit("media-update", payload);
                },
                move |err| {
                    if let Ok(mut m) = status_handle.state::<AppState>().media_error.lock() {
                        *m = err.clone();
                    }
                    let _ = status_handle.emit("media-status", err);
                },
            );
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_media_state,
            get_media_error,
            lookup_lyrics,
            search_online,
            search_candidates,
            use_online_lyrics,
            open_search,
            save_custom_lyrics,
            delete_custom_lyrics,
            get_track_settings,
            save_track_settings,
            set_locked,
            get_locked,
            open_editor,
            get_romaji_mode,
            set_romaji_mode,
            open_lyrics_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Floating Lyric");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn romaji_mode_cycles_and_serializes() {
        assert_eq!(RomajiMode::Off.next(), RomajiMode::Below);
        assert_eq!(RomajiMode::Below.next(), RomajiMode::Only);
        assert_eq!(RomajiMode::Only.next(), RomajiMode::Off);
        assert_eq!(
            serde_json::to_string(&RomajiMode::Below).unwrap(),
            "\"below\""
        );
    }

    #[test]
    fn config_roundtrip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        assert_eq!(AppConfig::load(&p).romaji_mode, RomajiMode::Off);
        AppConfig {
            romaji_mode: RomajiMode::Only,
        }
        .save(&p)
        .unwrap();
        assert_eq!(AppConfig::load(&p).romaji_mode, RomajiMode::Only);
        std::fs::write(&p, "{}").unwrap();
        assert_eq!(AppConfig::load(&p).romaji_mode, RomajiMode::Off);
    }
}
