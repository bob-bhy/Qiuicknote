mod ai;
mod clip;
mod db;
mod settings;
mod timeparse;

use chrono::{Local, NaiveDateTime, Timelike};
use rusqlite::Connection;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use timeparse::{parse_dt, Kind};

pub struct AppState {
    db: Mutex<Connection>,
    settings: Mutex<settings::Settings>,
    settings_path: PathBuf,
    clip: Arc<Mutex<clip::ClipState>>,
}

type R<T> = Result<T, String>;

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> NaiveDateTime {
    Local::now().naive_local().with_nanosecond(0).unwrap()
}

// ---------- 窗口 ----------

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn show_capture(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("capture") {
        if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) {
            let _ = w.hide();
            return;
        }
        let _ = w.center();
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app.emit("capture-open", ());
    }
}

/// 让提醒窗口刷新；窗口自己量好高度后调用 fit_reminder 显示在右下角。
fn ping_reminder(app: &AppHandle) {
    let _ = app.emit("reminder-open", ());
}

fn emit_changed(app: &AppHandle) {
    let _ = app.emit("items-changed", ());
    update_tray(app);
}

fn update_tray(app: &AppHandle) {
    let st = app.state::<AppState>();
    let n = {
        let db = st.db.lock().unwrap();
        db::overdue_count(&db, now()).unwrap_or(0)
    };
    if let Some(tray) = app.tray_by_id("main") {
        let tip = if n > 0 { format!("随手记 · {n} 件已过期") } else { "随手记".to_string() };
        let _ = tray.set_tooltip(Some(tip));
        #[cfg(target_os = "macos")]
        let _ = tray.set_title(if n > 0 { Some(n.to_string()) } else { None });
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let capture = MenuItem::with_id(app, "capture", "记一条", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "打开随手记", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&capture, &open, &quit])?;
    let mut b = TrayIconBuilder::with_id("main")
        .tooltip("随手记")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "capture" => show_capture(app),
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}

fn register_hotkey(app: &AppHandle, hotkey: &str) -> R<()> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    gs.register(hotkey).map_err(es)
}

// ---------- AI ----------

fn spawn_ai(app: &AppHandle, id: i64) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { run_ai(app, id).await });
}

async fn run_ai(app: AppHandle, id: i64) {
    let st = app.state::<AppState>();
    let (raw, s, examples) = {
        let db = st.db.lock().unwrap();
        let Ok(Some(it)) = db::get(&db, id) else { return };
        if !matches!(it.ai_status.as_str(), "pending" | "failed" | "nokey") {
            return;
        }
        let _ = db::mark_ai_attempt(&db, id, now());
        let ex = db::recent_corrections(&db, 10).unwrap_or_default();
        (it.raw, st.settings.lock().unwrap().clone(), ex)
    };
    let mut order = vec![s.provider.clone()];
    if !s.fallback.is_empty() && s.fallback != s.provider {
        order.push(s.fallback.clone());
    }
    let cfgs: Vec<settings::ProviderCfg> = order
        .iter()
        .filter_map(|k| s.providers.get(k))
        .filter(|c| !c.api_key.trim().is_empty())
        .cloned()
        .collect();
    if cfgs.is_empty() {
        {
            let db = st.db.lock().unwrap();
            let _ = db::set_ai_status(&db, id, "nokey");
        }
        emit_changed(&app);
        return;
    }
    let t = now();
    let hint = timeparse::describe(&timeparse::parse(&raw, t));
    for cfg in &cfgs {
        match ai::organize(cfg, &raw, t, &s.categories, &hint, &examples).await {
            Ok(out) => {
                let (parsed, confident) = ai::to_parsed(&out);
                let plan = timeparse::plan(&parsed, t);
                let category = if s.categories.contains(&out.category) { out.category.clone() } else { String::new() };
                let title = match out.title.trim() {
                    "" => raw.chars().take(40).collect(),
                    t => t.to_string(),
                };
                {
                    let db = st.db.lock().unwrap();
                    let _ = db::apply_ai(&db, id, &title, out.note.trim(), &category, &plan, !confident || plan.defaulted);
                }
                emit_changed(&app);
                return;
            }
            Err(e) => eprintln!("AI 整理失败（{}）：{e}", cfg.base_url),
        }
    }
    {
        let db = st.db.lock().unwrap();
        let _ = db::set_ai_status(&db, id, "failed");
    }
    emit_changed(&app);
}

// ---------- 定时检查 ----------

fn tick(app: &AppHandle) {
    let st = app.state::<AppState>();
    let t = now();
    let (fired, retry) = {
        let db = st.db.lock().unwrap();
        let due = db::due_to_fire(&db, t).unwrap_or_default();
        for it in &due {
            let next = timeparse::repeat_after_fire(it.kind, it.due_at.as_deref().and_then(parse_dt), t);
            let _ = db::mark_fired(&db, it.id, next, t);
        }
        (!due.is_empty(), db::pending_ai(&db, t).unwrap_or_default())
    };
    if fired {
        emit_changed(app);
        ping_reminder(app);
    } else {
        update_tray(app);
    }
    for id in retry {
        spawn_ai(app, id);
    }
}

// ---------- 给前端调用的命令 ----------

#[tauri::command]
async fn add_item(app: AppHandle, raw: String) -> R<db::Item> {
    let raw = raw.trim().to_string();
    if raw.is_empty() {
        return Err("内容是空的".into());
    }
    let t = now();
    let plan = timeparse::plan(&timeparse::parse(&raw, t), t);
    let title: String = raw.chars().take(40).collect();
    let item = {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        let id = db::insert(&db, &raw, &title, &plan, t).map_err(es)?;
        db::get(&db, id).map_err(es)?.ok_or("保存失败")?
    };
    emit_changed(&app);
    spawn_ai(&app, item.id);
    Ok(item)
}

#[tauri::command]
fn list_items(st: State<AppState>, view: String, category: Option<String>, query: Option<String>) -> R<Vec<db::Item>> {
    let db = st.db.lock().unwrap();
    db::list(&db, &view, category.as_deref(), query.as_deref(), now()).map_err(es)
}

#[derive(Serialize)]
struct Counts {
    today: i64,
    overdue: i64,
}

#[tauri::command]
fn counts(st: State<AppState>) -> R<Counts> {
    let db = st.db.lock().unwrap();
    let (today, overdue) = db::counts(&db, now()).map_err(es)?;
    Ok(Counts { today, overdue })
}

#[tauri::command]
fn update_item(
    app: AppHandle,
    st: State<AppState>,
    id: i64,
    title: String,
    category: String,
    kind: String,
    due_at: Option<String>,
) -> R<()> {
    let t = now();
    let due = due_at.as_deref().and_then(parse_dt);
    let kind = Kind::parse(&kind);
    if kind != Kind::None && due.is_none() {
        return Err("请填写时间".into());
    }
    let plan = timeparse::plan_for(kind, due, t);
    {
        let db = st.db.lock().unwrap();
        db::user_update(&db, id, title.trim(), &category, &plan, t).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn complete_item(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        db::complete(&db, id, now()).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn reopen_item(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        let it = db::get(&db, id).map_err(es)?.ok_or("找不到这条待办")?;
        let t = now();
        let plan = timeparse::plan_for(it.kind, it.due_at.as_deref().and_then(parse_dt), t);
        let next = plan.next_remind_at.map(|n| n.max(t));
        db::reopen(&db, id, next).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn delete_item(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        db::delete(&db, id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

/// mode: hour（1 小时后）/ tomorrow（明天 9:00）
#[tauri::command]
fn snooze_item(app: AppHandle, st: State<AppState>, id: i64, mode: String) -> R<()> {
    let t = now();
    let next = if mode == "hour" { timeparse::snooze_hour(t) } else { timeparse::snooze_tomorrow(t) };
    {
        let db = st.db.lock().unwrap();
        db::snooze(&db, id, next).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn alerting_items(st: State<AppState>) -> R<Vec<db::Item>> {
    let db = st.db.lock().unwrap();
    db::alerting(&db).map_err(es)
}

#[tauri::command]
fn hide_window(app: AppHandle, label: String) {
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.hide();
    }
}

#[tauri::command]
fn open_main(app: AppHandle) {
    show_main(&app);
}

/// 提醒窗口按内容调整高度，放到主屏幕右下角并显示（不抢焦点）。
#[tauri::command]
fn fit_reminder(app: AppHandle, height: f64) -> R<()> {
    let w = app.get_webview_window("reminder").ok_or("找不到提醒窗口")?;
    let h = height.clamp(120.0, 560.0);
    w.set_size(LogicalSize::new(380.0, h)).map_err(es)?;
    if let Ok(Some(m)) = w.primary_monitor() {
        let sf = m.scale_factor();
        let (ms, mp) = (m.size(), m.position());
        let (pw, ph) = ((380.0 * sf) as i32, (h * sf) as i32);
        let x = mp.x + ms.width as i32 - pw - (16.0 * sf) as i32;
        let y = mp.y + ms.height as i32 - ph - (72.0 * sf) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    w.show().map_err(es)?;
    let _ = w.set_always_on_top(true);
    Ok(())
}

#[tauri::command]
fn capture_prefill(st: State<AppState>) -> Option<String> {
    clip::take_fresh(&st.clip)
}

#[tauri::command]
fn get_settings(st: State<AppState>) -> settings::Settings {
    st.settings.lock().unwrap().clone()
}

#[tauri::command]
fn save_settings(app: AppHandle, st: State<AppState>, s: settings::Settings) -> R<()> {
    let old = st.settings.lock().unwrap().clone();
    if s.hotkey != old.hotkey {
        if let Err(e) = register_hotkey(&app, &s.hotkey) {
            let _ = register_hotkey(&app, &old.hotkey);
            return Err(format!("快捷键 {} 设置失败（可能被别的软件占用）：{e}", s.hotkey));
        }
    }
    if s.autostart != old.autostart {
        let al = app.autolaunch();
        let _ = if s.autostart { al.enable() } else { al.disable() };
    }
    settings::save(&st.settings_path, &s)?;
    *st.settings.lock().unwrap() = s;
    {
        let db = st.db.lock().unwrap();
        let _ = db::requeue_ai(&db);
    }
    Ok(())
}

/// 用一条例句试一下 AI 设置是否能用。
#[tauri::command]
async fn test_ai(app: AppHandle, cfg: settings::ProviderCfg) -> R<String> {
    if cfg.api_key.trim().is_empty() {
        return Err("请先填写 API Key".into());
    }
    let cats = app.state::<AppState>().settings.lock().unwrap().categories.clone();
    let t = now();
    let raw = "提醒我 L-SLA-261126-FT 下周三得发货了";
    let hint = timeparse::describe(&timeparse::parse(raw, t));
    let out = ai::organize(&cfg, raw, t, &cats, &hint, &[]).await?;
    let (p, _) = ai::to_parsed(&out);
    let plan = timeparse::plan(&p, t);
    let when = plan.due_at.map(|d| d.format("%m月%d日 %H:%M").to_string()).unwrap_or_else(|| "不提醒".into());
    Ok(format!("可以用。例句「{raw}」→ 标题「{}」，{when}，分类「{}」", out.title, out.category))
}

// ---------- 自检（只在 CI 里用：设置环境变量 QUICKNOTE_SELFTEST=结果文件路径） ----------

fn selftest_path() -> Option<PathBuf> {
    std::env::var_os("QUICKNOTE_SELFTEST").map(PathBuf::from)
}

#[tauri::command]
async fn selftest_mode() -> bool {
    selftest_path().is_some()
}

#[tauri::command]
async fn ping_async() -> String {
    "pong".into()
}

#[tauri::command]
fn ping_sync() -> String {
    "pong".into()
}

#[tauri::command]
async fn selftest_report(app: AppHandle, ok: bool, log: String) {
    if let Some(p) = selftest_path() {
        let _ = std::fs::write(&p, format!("{}\n{log}\n", if ok { "OK" } else { "FAIL" }));
    }
    app.exit(if ok { 0 } else { 1 });
}

fn start_selftest_watchdog() {
    if let Some(p) = selftest_path() {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(90));
            let _ = std::fs::write(&p, "TIMEOUT：90 秒内界面没有报告结果（命令调用可能卡住了）\n");
            std::process::exit(3);
        });
    }
}

pub fn run() {
    start_selftest_watchdog();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        show_capture(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let conn = db::open(&dir.join("quicknote.db"))?;
            let settings_path = dir.join("settings.json");
            let s = settings::load(&settings_path);
            if !settings_path.exists() {
                let _ = settings::save(&settings_path, &s);
            }
            let clip_state = Arc::new(Mutex::new(clip::ClipState::default()));
            clip::start(clip_state.clone());
            let (hotkey, autostart) = (s.hotkey.clone(), s.autostart);
            app.manage(AppState {
                db: Mutex::new(conn),
                settings: Mutex::new(s),
                settings_path,
                clip: clip_state,
            });

            let handle = app.handle().clone();
            if let Err(e) = register_hotkey(&handle, &hotkey) {
                eprintln!("快捷键注册失败：{e}");
            }
            if autostart {
                let _ = app.autolaunch().enable();
            }
            build_tray(&handle)?;
            if !std::env::args().any(|a| a == "--hidden") {
                show_main(&handle);
            }

            // 每 20 秒检查一次到点的提醒；启动时立刻检查，补上关机期间错过的
            std::thread::spawn(move || loop {
                tick(&handle);
                std::thread::sleep(Duration::from_secs(20));
            });
            Ok(())
        })
        .on_window_event(|w, ev| {
            // 关窗口只是隐藏，软件留在托盘里继续提醒
            if let WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            add_item,
            list_items,
            counts,
            update_item,
            complete_item,
            reopen_item,
            delete_item,
            snooze_item,
            alerting_items,
            hide_window,
            open_main,
            fit_reminder,
            capture_prefill,
            get_settings,
            save_settings,
            test_ai,
            selftest_mode,
            ping_async,
            ping_sync,
            selftest_report,
        ])
        .build(tauri::generate_context!())
        .expect("启动随手记失败")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main(_app);
            }
        });
}
