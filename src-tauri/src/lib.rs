//! EPUBビューアー Mac版（Tauri）
//! 文字中心（リフロー型）と固定レイアウト型の両対応。
//! 画面はElectron版から流用し、EPUB解析・履歴・本棚などの管理まわりをRustで担う。
//! 提供：ヨキワークス https://joki-works.com

use epub_core::{
    inject_reader, is_html_path, mime_type, natural_compare, normalize_path, percent_decode,
    strip_scripts, EpubBook, InjectParams,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

const APP_NAME: &str = "EPUBビューアー";
const INJECT_CSS: &str = include_str!("inject.css");
const INJECT_JS: &str = include_str!("inject.js");

// ---------- 状態保存 ----------
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryEntry {
    file_path: String,
    source_name: String,
    title: String,
    author: String,
    fixed: bool,
    idx: usize,
    frac: f64,
    progress: f64,
    finished: bool,
    updated: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LastRead {
    file_path: String,
    idx: usize,
    frac: f64,
}

#[derive(Clone, Serialize, Deserialize)]
struct WindowBounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PersistedState {
    font_scale: u32,
    /// 0:自動(横長) 1:常に見開き 2:常に1ページ
    spread_mode: u32,
    shelf_folder: String,
    history: Vec<HistoryEntry>,
    last: Option<LastRead>,
    window_bounds: Option<WindowBounds>,
}

impl Default for PersistedState {
    fn default() -> Self {
        PersistedState {
            font_scale: 100,
            spread_mode: 0,
            shelf_folder: String::new(),
            history: Vec::new(),
            last: None,
            window_bounds: None,
        }
    }
}

struct Inner {
    persisted: PersistedState,
    current_book: Option<Arc<EpubBook>>,
    pending_open_path: Option<String>,
    config_dir: PathBuf,
}

struct AppState {
    inner: Mutex<Inner>,
}

impl AppState {
    fn save(&self, inner: &Inner) {
        let _ = std::fs::create_dir_all(&inner.config_dir);
        if let Ok(json) = serde_json::to_string_pretty(&inner.persisted) {
            let _ = std::fs::write(inner.config_dir.join("state.json"), json);
        }
    }
}

fn load_persisted(config_dir: &Path) -> PersistedState {
    std::fs::read_to_string(config_dir.join("state.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

// ---------- 本棚 ----------
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShelfBook {
    name: String,
    file_path: String,
    rel_path: String,
}

fn collect_epubs(folder: &Path, prefix: &str, out: &mut Vec<ShelfBook>) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let full = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        if file_type.is_dir() {
            collect_epubs(&full, &format!("{}{}/", prefix, name), out);
        } else if name.to_lowercase().ends_with(".epub") {
            out.push(ShelfBook {
                name: name.clone(),
                file_path: full.to_string_lossy().into_owned(),
                rel_path: format!("{}{}", prefix, name),
            });
        }
    }
}

fn list_epubs_in(folder: &str) -> Vec<ShelfBook> {
    let mut out = Vec::new();
    if !folder.is_empty() {
        collect_epubs(Path::new(folder), "", &mut out);
    }
    out.sort_by(|a, b| natural_compare(&a.rel_path, &b.rel_path));
    out
}

// ---------- コマンド ----------
#[tauri::command]
fn get_initial(state: State<AppState>, app: AppHandle) -> serde_json::Value {
    let inner = state.inner.lock().unwrap();
    serde_json::json!({
        "fontScale": inner.persisted.font_scale,
        "spreadMode": inner.persisted.spread_mode,
        "shelfFolder": inner.persisted.shelf_folder,
        "history": inner.persisted.history,
        "last": inner.persisted.last,
        "pendingOpenPath": inner.pending_open_path,
        "version": app.package_info().version.to_string(),
    })
}

#[tauri::command]
fn open_book(state: State<AppState>, file_path: String) -> serde_json::Value {
    match EpubBook::open(&file_path) {
        Ok(book) => {
            let mut meta = serde_json::to_value(book.meta()).unwrap_or_default();
            let mut inner = state.inner.lock().unwrap();
            let entry = inner
                .persisted
                .history
                .iter()
                .find(|h| h.file_path == file_path);
            let (resume_idx, resume_frac) = match entry {
                Some(entry) if !entry.finished => (entry.idx, entry.frac),
                _ => (0, 0.0),
            };
            inner.current_book = Some(Arc::new(book));
            if let Some(object) = meta.as_object_mut() {
                object.insert("resumeIdx".to_string(), serde_json::json!(resume_idx));
                object.insert("resumeFrac".to_string(), serde_json::json!(resume_frac));
            }
            serde_json::json!({ "ok": true, "book": meta })
        }
        Err(error) => serde_json::json!({ "ok": false, "error": error }),
    }
}

#[tauri::command]
async fn choose_epub(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .set_title("EPUBを開く")
        .add_filter("EPUB", &["epub"])
        .blocking_pick_file()
        .and_then(|path| path.into_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
async fn choose_shelf_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let folder = match app
        .dialog()
        .file()
        .set_title("本棚フォルダを選ぶ")
        .blocking_pick_folder()
        .and_then(|path| path.into_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
    {
        Some(folder) => folder,
        None => return Ok(None),
    };
    let mut inner = state.inner.lock().unwrap();
    inner.persisted.shelf_folder = folder.clone();
    state.save(&inner);
    Ok(Some(folder))
}

#[tauri::command]
fn list_shelf(state: State<AppState>) -> serde_json::Value {
    let inner = state.inner.lock().unwrap();
    serde_json::json!({
        "folder": inner.persisted.shelf_folder,
        "books": list_epubs_in(&inner.persisted.shelf_folder),
        "history": inner.persisted.history,
    })
}

/// 読み終わった後の次送り: 本棚フォルダ優先、なければ今の本と同じフォルダ
#[tauri::command]
fn next_book(state: State<AppState>, current_path: String) -> serde_json::Value {
    let shelf_folder = {
        let inner = state.inner.lock().unwrap();
        inner.persisted.shelf_folder.clone()
    };
    let mut books = list_epubs_in(&shelf_folder);
    let mut index = books.iter().position(|b| b.file_path == current_path);
    if index.is_none() {
        let parent = Path::new(&current_path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        books = list_epubs_in(&parent);
        index = books.iter().position(|b| b.file_path == current_path);
    }
    match index {
        None => serde_json::json!({ "ok": false, "reason": "not-found" }),
        Some(index) if index + 1 >= books.len() => {
            serde_json::json!({ "ok": false, "reason": "no-next" })
        }
        Some(index) => serde_json::json!({
            "ok": true,
            "filePath": books[index + 1].file_path,
            "name": books[index + 1].name,
        }),
    }
}

#[tauri::command]
fn save_progress(state: State<AppState>, entry: HistoryEntry) -> bool {
    let mut inner = state.inner.lock().unwrap();
    inner.persisted.last = Some(LastRead {
        file_path: entry.file_path.clone(),
        idx: entry.idx,
        frac: entry.frac,
    });
    inner
        .persisted
        .history
        .retain(|h| h.file_path != entry.file_path);
    inner.persisted.history.insert(0, entry);
    inner.persisted.history.truncate(50);
    state.save(&inner);
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    font_scale: Option<u32>,
    spread_mode: Option<u32>,
}

#[tauri::command]
fn save_settings(state: State<AppState>, settings: Settings) -> bool {
    let mut inner = state.inner.lock().unwrap();
    if let Some(font_scale) = settings.font_scale {
        inner.persisted.font_scale = font_scale;
    }
    if let Some(spread_mode) = settings.spread_mode {
        inner.persisted.spread_mode = spread_mode;
    }
    state.save(&inner);
    true
}

#[tauri::command]
fn open_external(url: String) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return false;
    }
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(&url).spawn();
    #[cfg(target_os = "linux")]
    let result = std::process::Command::new("xdg-open").arg(&url).spawn();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("cmd")
        .args(["/C", "start", "", &url])
        .spawn();
    result.is_ok()
}

#[tauri::command]
fn ready(state: State<AppState>, app: AppHandle) {
    let pending = {
        let mut inner = state.inner.lock().unwrap();
        inner.pending_open_path.take()
    };
    if let Some(file_path) = pending {
        let _ = app.emit("open-file", file_path);
    }
}

// ---------- epub:// プロトコル（本文配信） ----------
fn parse_query(query: Option<&str>) -> HashMap<String, String> {
    let mut params = HashMap::new();
    if let Some(query) = query {
        for pair in query.split('&') {
            if let Some((key, value)) = pair.split_once('=') {
                params.insert(
                    percent_decode(&key.replace('+', " ")),
                    percent_decode(&value.replace('+', " ")),
                );
            }
        }
    }
    params
}

fn handle_epub_protocol(
    app: &AppHandle,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let not_found = || {
        tauri::http::Response::builder()
            .status(404)
            .header("content-type", "text/plain; charset=utf-8")
            .body(b"not found".to_vec())
            .unwrap()
    };
    let state = app.state::<AppState>();
    let (book, font_scale) = {
        let inner = state.inner.lock().unwrap();
        (inner.current_book.clone(), inner.persisted.font_scale)
    };
    let book = match book {
        Some(book) => book,
        None => return not_found(),
    };
    let uri = request.uri();
    let entry_path = normalize_path(&percent_decode(uri.path().trim_start_matches('/')));
    let bytes = match book.read_entry(&entry_path) {
        Ok(Some(bytes)) => bytes,
        _ => return not_found(),
    };
    let body = if is_html_path(&entry_path) {
        let params = parse_query(uri.query());
        let get = |key: &str| params.get(key).cloned().unwrap_or_default();
        let html = strip_scripts(&String::from_utf8_lossy(&bytes));
        let injected = inject_reader(
            &book,
            &html,
            &InjectParams {
                idx: get("idx").parse().unwrap_or(0),
                gen: get("gen").parse().unwrap_or(0),
                frac: get("frac").parse().unwrap_or(0.0),
                anchor: get("anchor"),
                align: {
                    let align = get("align");
                    if align.is_empty() {
                        "center".to_string()
                    } else {
                        align
                    }
                },
                font_scale,
            },
            INJECT_CSS,
            INJECT_JS,
        );
        injected.into_bytes()
    } else {
        bytes
    };
    tauri::http::Response::builder()
        .status(200)
        .header("content-type", mime_type(Some(&book), &entry_path))
        .header("cache-control", "no-store")
        .body(body)
        .unwrap()
}

// ---------- メニュー ----------
fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let about_metadata = AboutMetadata {
        name: Some(APP_NAME.to_string()),
        version: Some(app.package_info().version.to_string()),
        copyright: Some("ヨキワークス　joki-works.com".to_string()),
        comments: Some(
            "文字中心（リフロー型）と固定レイアウト型の両方を読めるEPUBビューアーです。\nDRMで暗号化されたEPUBは開けません。"
                .to_string(),
        ),
        website: Some("https://joki-works.com".to_string()),
        ..Default::default()
    };
    let app_menu = Submenu::with_items(
        app,
        APP_NAME,
        true,
        &[
            &PredefinedMenuItem::about(
                app,
                Some(&format!("{}について", APP_NAME)),
                Some(about_metadata),
            )?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some(&format!("{}を隠す", APP_NAME)))?,
            &PredefinedMenuItem::hide_others(app, Some("ほかを隠す"))?,
            &PredefinedMenuItem::show_all(app, Some("すべて表示"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, Some(&format!("{}を終了", APP_NAME)))?,
        ],
    )?;
    let file_menu = Submenu::with_items(
        app,
        "ファイル",
        true,
        &[
            &MenuItem::with_id(app, "open", "EPUBを開く…", true, Some("CmdOrCtrl+O"))?,
            &MenuItem::with_id(
                app,
                "choose-shelf",
                "本棚フォルダを選ぶ…",
                true,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, Some("ウインドウを閉じる"))?,
        ],
    )?;
    let view_menu = Submenu::with_items(
        app,
        "表示",
        true,
        &[
            &MenuItem::with_id(
                app,
                "toggle-menu",
                "メニューを表示／隠す",
                true,
                Some("CmdOrCtrl+Shift+M"),
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "font-plus", "文字を大きく", true, Some("CmdOrCtrl+="))?,
            &MenuItem::with_id(app, "font-minus", "文字を小さく", true, Some("CmdOrCtrl+-"))?,
            &MenuItem::with_id(app, "spread", "見開きを切り替え", true, None::<&str>)?,
            &MenuItem::with_id(
                app,
                "shift",
                "1ページ送る（見開きのずれ直し）",
                true,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, Some("フルスクリーン"))?,
        ],
    )?;
    let go_menu = Submenu::with_items(
        app,
        "移動",
        true,
        &[
            &MenuItem::with_id(app, "next", "次へ", true, Some("CmdOrCtrl+Right"))?,
            &MenuItem::with_id(app, "prev", "前へ", true, Some("CmdOrCtrl+Left"))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "toc", "目次", true, Some("CmdOrCtrl+T"))?,
            &MenuItem::with_id(app, "history", "履歴", true, Some("CmdOrCtrl+Y"))?,
            &MenuItem::with_id(app, "shelf", "本棚", true, Some("CmdOrCtrl+B"))?,
        ],
    )?;
    let window_menu = Submenu::with_items(
        app,
        "ウインドウ",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("最小化"))?,
            &PredefinedMenuItem::maximize(app, Some("拡大／縮小"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::bring_all_to_front(app, Some("すべてを手前に移動"))?,
        ],
    )?;
    let help_menu = Submenu::with_items(
        app,
        "ヘルプ",
        true,
        &[&MenuItem::with_id(
            app,
            "open-website",
            "ヨキワークス（joki-works.com）",
            true,
            None::<&str>,
        )?],
    )?;
    Menu::with_items(
        app,
        &[
            &app_menu,
            &file_menu,
            &view_menu,
            &go_menu,
            &window_menu,
            &help_menu,
        ],
    )
}

fn restore_window_bounds(window: &WebviewWindow, bounds: &Option<WindowBounds>) {
    if let Some(bounds) = bounds {
        let _ = window.set_size(tauri::LogicalSize::new(bounds.width, bounds.height));
        let _ = window.set_position(tauri::LogicalPosition::new(bounds.x, bounds.y));
    }
}

fn save_window_bounds(app: &AppHandle, window: &WebviewWindow) {
    if window.is_fullscreen().unwrap_or(false) {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    if let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) {
        let state = app.state::<AppState>();
        let mut inner = state.inner.lock().unwrap();
        inner.persisted.window_bounds = Some(WindowBounds {
            x: position.x as f64 / scale,
            y: position.y as f64 / scale,
            width: size.width as f64 / scale,
            height: size.height as f64 / scale,
        });
        state.save(&inner);
    }
}

pub fn run() {
    let arg_file = std::env::args()
        .skip(1)
        .find(|arg| arg.to_lowercase().ends_with(".epub") && Path::new(arg).exists());

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_uri_scheme_protocol("epub", |ctx, request| {
            handle_epub_protocol(ctx.app_handle(), request)
        })
        .invoke_handler(tauri::generate_handler![
            get_initial,
            open_book,
            choose_epub,
            choose_shelf_folder,
            list_shelf,
            next_book,
            save_progress,
            save_settings,
            open_external,
            ready
        ])
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "open-website" {
                open_external("https://joki-works.com".to_string());
            } else {
                let _ = app.emit("menu-action", id);
            }
        })
        .setup(move |app| {
            let config_dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let persisted = load_persisted(&config_dir);
            let bounds = persisted.window_bounds.clone();
            app.manage(AppState {
                inner: Mutex::new(Inner {
                    persisted,
                    current_book: None,
                    pending_open_path: arg_file.clone(),
                    config_dir,
                }),
            });
            let menu = build_menu(app.handle())?;
            app.set_menu(menu)?;
            if let Some(window) = app.get_webview_window("main") {
                restore_window_bounds(&window, &bounds);
                let _ = window.show();
                let _ = window.set_focus();
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if let Some(webview_window) = window.app_handle().get_webview_window("main") {
                    save_window_bounds(window.app_handle(), &webview_window);
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("EPUBビューアーの起動に失敗しました");

    app.run(|app_handle, event| {
        // FinderでEPUBをダブルクリック／「このアプリケーションで開く」
        if let RunEvent::Opened { urls } = event {
            for url in urls {
                if let Ok(path) = url.to_file_path() {
                    let file_path = path.to_string_lossy().into_owned();
                    let state = app_handle.state::<AppState>();
                    {
                        let mut inner = state.inner.lock().unwrap();
                        inner.pending_open_path = Some(file_path.clone());
                    }
                    let _ = app_handle.emit("open-file", file_path);
                    if let Some(window) = app_handle.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.set_focus();
                    }
                }
            }
        }
    });
}
