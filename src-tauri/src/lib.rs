mod advise;
mod ai;
mod ask;
mod assist;
mod backup;
mod clip;
mod db;
mod detail;
mod events;
mod export;
mod follow;
mod holidays;
mod inbox;
mod insight;
mod plan;
mod repeat;
mod report;
mod search;
mod settings;
mod timeparse;
mod trash;
mod update;
mod voice;
mod wrapup;

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, Timelike};
use rusqlite::Connection;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use timeparse::{parse_dt, Kind};

pub struct AppState {
    db: Mutex<Connection>,
    settings: Mutex<settings::Settings>,
    settings_path: PathBuf,
    clip: Arc<Mutex<clip::ClipState>>,
    update: Mutex<Option<UpdateInfo>>,
    update_found: Mutex<Option<update::Found>>,
    hotkey_error: Mutex<Option<String>>,
    /// 数据目录（数据库、设置、默认的备份文件夹都在这里）
    data_dir: PathBuf,
    /// 托盘菜单里的状态行、开机启动勾选项
    tray_status: Mutex<Option<MenuItem<tauri::Wry>>>,
    tray_auto: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    tray_widget: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    /// 桌面小窗挪过位置、改过大小，还没存进设置文件
    widget_dirty: Mutex<bool>,
    /// 第一次关掉主窗口：在右下角提示一下「还在后台运行」
    tray_hint: Mutex<bool>,
    /// 上次自动备份失败的原因（设置里显示）
    backup_error: Mutex<Option<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    version: String,
    notes: String,
}

type R<T> = Result<T, String>;

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> NaiveDateTime {
    Local::now().naive_local().with_nanosecond(0).unwrap()
}

pub(crate) fn now_local() -> NaiveDateTime {
    now()
}

async fn tokio_sleep(secs: u64) {
    tokio::time::sleep(Duration::from_secs(secs)).await;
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
        // 上次显示过回答、变高了的，先恢复原来的高度再居中
        let _ = size_capture(&w, 96.0);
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
    let (n, today) = {
        let db = st.db.lock().unwrap();
        let c = db::counts(&db, now()).unwrap_or_default();
        (c.overdue, c.today)
    };
    // 先把菜单项拿出来再改字：改菜单要回到主线程去做，不能拿着锁等（Mac 上会和主线程互相等住）
    let status = st.tray_status.lock().unwrap().clone();
    if let Some(item) = status {
        let text = match (today, n) {
            (0, _) => "今天没有要做的事了".to_string(),
            (t, 0) => format!("今天还有 {t} 件事"),
            (t, o) => format!("今天还有 {t} 件事 · {o} 件已过期"),
        };
        let _ = item.set_text(text);
    }
    if let Some(tray) = app.tray_by_id("main") {
        let tip = if n > 0 { format!("随手记 · {n} 件已过期") } else { "随手记".to_string() };
        let _ = tray.set_tooltip(Some(tip));
        #[cfg(target_os = "macos")]
        let _ = tray.set_title(if n > 0 { Some(n.to_string()) } else { None });
    }
}

/// 语音记一条要用麦克风：页面要用时直接允许（系统第一次还会问一次），其他权限按默认处理
fn mic_only(_: tauri::Webview, kind: tauri::webview::PermissionKind) -> tauri::webview::PermissionResponse {
    match kind {
        tauri::webview::PermissionKind::Microphone => tauri::webview::PermissionResponse::Allow,
        _ => tauri::webview::PermissionResponse::Default,
    }
}

/// 三个窗口在状态准备好之后再创建：否则 Windows 上页面加载太快，
/// 会在数据库还没打开时就调用后台命令而失败（第一版左栏空白就是这个原因）。
fn create_windows(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("main.html".into()))
        .on_permission_request(mic_only)
        .title("随手记")
        .inner_size(960.0, 680.0)
        .min_inner_size(720.0, 480.0)
        .visible(false)
        .center()
        .build()?;
    WebviewWindowBuilder::new(app, "capture", WebviewUrl::App("capture.html".into()))
        .on_permission_request(mic_only)
        .title("随手记一条")
        .inner_size(620.0, 96.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .center()
        .build()?;
    WebviewWindowBuilder::new(app, "reminder", WebviewUrl::App("reminder.html".into()))
        .title("随手记提醒")
        .inner_size(380.0, 140.0)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .build()?;
    let (top, rect, folded) = {
        let st = app.state::<AppState>();
        let s = st.settings.lock().unwrap();
        (s.widget_top, s.widget_rect.clone(), s.widget_folded)
    };
    let w = WebviewWindowBuilder::new(app, "widget", WebviewUrl::App("widget.html".into()))
        .title("随手记 · 今天")
        .inner_size(300.0, 420.0)
        .min_inner_size(WG_MIN.0, WG_MIN.1)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(top)
        // Mac 换桌面（Space）、别的软件全屏时小窗不跟着消失
        .visible_on_all_workspaces(true)
        .visible(false)
        .focused(false)
        .build()?;
    place_widget(&w, &rect);
    if folded {
        fold_widget(&w, true);
    }
    Ok(())
}

/// 收起来的竖边多大（逻辑像素）
const WG_BAR: (f64, f64) = (22.0, 120.0);
const WG_MIN: (f64, f64) = (240.0, 180.0);

/// 小窗收成一条竖边 / 展开。小窗在屏幕右半边就贴着它的右边收、往左展开；在左半边反过来。
/// 展开时用上次展开的大小，从竖边现在的位置展开（竖边拖到哪就在哪展开），不超出屏幕。
fn fold_widget(w: &tauri::WebviewWindow, fold: bool) {
    let sf = w.scale_factor().unwrap_or(1.0);
    let (Ok(p), Ok(sz)) = (w.outer_position(), w.inner_size()) else { return };
    let cw = sz.width as i32;
    let mon = w.current_monitor().ok().flatten().or_else(|| w.primary_monitor().ok().flatten());
    let (mx, my, mw, mh) = match &mon {
        Some(m) => (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32),
        None => (0, 0, 1 << 20, 1 << 20),
    };
    let right = p.x + cw / 2 > mx + mw / 2;
    if fold {
        let (bw, bh) = ((WG_BAR.0 * sf).round() as i32, (WG_BAR.1 * sf).round() as i32);
        // 先把最小尺寸放小，不然系统不让缩这么窄
        let _ = w.set_min_size(Some(LogicalSize::new(WG_BAR.0, WG_BAR.1)));
        let _ = w.set_size(tauri::PhysicalSize::new(bw as u32, bh as u32));
        // Linux 上设成不能拉大小会把窗口固定在原来的大小，就不设了
        #[cfg(not(target_os = "linux"))]
        let _ = w.set_resizable(false);
        let x = if right { p.x + cw - bw } else { p.x };
        let _ = w.set_position(PhysicalPosition::new(x, p.y));
    } else {
        let rect = w.app_handle().state::<AppState>().settings.lock().unwrap().widget_rect.clone();
        let (mut ew, mut eh) = match *rect.as_slice() {
            [_, _, a, b] if a >= 160 && b >= 120 => (a, b),
            _ => ((300.0 * sf) as i32, (420.0 * sf) as i32),
        };
        ew = ew.min(mw);
        eh = eh.min(mh);
        let x = if right { p.x + cw - ew } else { p.x };
        let x = x.clamp(mx, (mx + mw - ew).max(mx));
        let y = p.y.clamp(my, (my + mh - eh).max(my));
        let _ = w.set_resizable(true);
        let _ = w.set_size(tauri::PhysicalSize::new(ew as u32, eh as u32));
        let _ = w.set_position(PhysicalPosition::new(x, y));
        let _ = w.set_min_size(Some(LogicalSize::new(WG_MIN.0, WG_MIN.1)));
    }
}

/// 桌面小窗放回上次的位置；第一次用（或者那块屏幕已经拔掉了）放在主屏幕右上角
fn place_widget(w: &tauri::WebviewWindow, rect: &[i32]) {
    if let [x, y, width, height] = *rect {
        let on_screen = w.available_monitors().unwrap_or_default().iter().any(|m| {
            let (p, sz) = (m.position(), m.size());
            x + 40 >= p.x && x + 40 < p.x + sz.width as i32 && y + 10 >= p.y && y + 10 < p.y + sz.height as i32
        });
        if on_screen && width >= 160 && height >= 120 {
            let _ = w.set_size(tauri::PhysicalSize::new(width as u32, height as u32));
            let _ = w.set_position(PhysicalPosition::new(x, y));
            return;
        }
    }
    if let Ok(Some(m)) = w.primary_monitor() {
        let sf = m.scale_factor();
        let (ms, mp) = (m.size(), m.position());
        let x = mp.x + ms.width as i32 - (300.0 * sf) as i32 - (24.0 * sf) as i32;
        let y = mp.y + (80.0 * sf) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

/// 打开、收起桌面小窗，或者改「钉在最前面」：设置、窗口、托盘菜单里的勾一起改
fn set_widget(app: &AppHandle, on: Option<bool>, top: Option<bool>) -> R<()> {
    let st = app.state::<AppState>();
    let (on, top) = {
        let mut s = st.settings.lock().unwrap();
        if let Some(v) = on {
            s.widget_on = v;
        }
        if let Some(v) = top {
            s.widget_top = v;
        }
        settings::save(&st.settings_path, &s)?;
        (s.widget_on, s.widget_top)
    };
    if let Some(w) = app.get_webview_window("widget") {
        let _ = w.set_always_on_top(top);
        if on {
            if w.is_minimized().unwrap_or(false) {
                let _ = w.unminimize();
            }
            let _ = w.show();
        } else {
            let _ = w.hide();
        }
    }
    let item = st.tray_widget.lock().unwrap().clone();
    if let Some(item) = item {
        let _ = item.set_checked(on);
    }
    let _ = app.emit("settings-changed", ());
    Ok(())
}

/// 小窗挪动、拉大小以后记下来（先记在内存里，定时存进设置文件）
fn remember_widget_rect(w: &tauri::Window) {
    if !w.is_visible().unwrap_or(false) || w.is_minimized().unwrap_or(false) {
        return;
    }
    let (Ok(p), Ok(sz)) = (w.outer_position(), w.inner_size()) else { return };
    // Windows 最小化时会报一个 (-32000, -32000) 的位置，不能记
    if p.x <= -30000 || p.y <= -30000 {
        return;
    }
    let st = w.app_handle().state::<AppState>();
    let mut s = st.settings.lock().unwrap();
    // 收成竖边时不记（记的是展开时的位置和大小）
    if s.widget_folded || (sz.width as f64) < WG_MIN.0 * w.scale_factor().unwrap_or(1.0) - 1.0 {
        return;
    }
    s.widget_rect = vec![p.x, p.y, sz.width as i32, sz.height as i32];
    drop(s);
    *st.widget_dirty.lock().unwrap() = true;
}

fn save_widget_rect(app: &AppHandle) {
    let st = app.state::<AppState>();
    let dirty = std::mem::replace(&mut *st.widget_dirty.lock().unwrap(), false);
    if dirty {
        let s = st.settings.lock().unwrap();
        let _ = settings::save(&st.settings_path, &s);
    }
}

/// 小窗最后一次报平安的时间（小窗页面每 20 秒调一次 widget_alive）
static WIDGET_PING: Mutex<Option<std::time::Instant>> = Mutex::new(None);

#[tauri::command]
fn widget_alive() {
    *WIDGET_PING.lock().unwrap() = Some(std::time::Instant::now());
}

/// 小窗该开着却看不见了，就把它找回来（0.27.0）。每 2 秒看一次，这几种情况会让小窗「自己消失」：
/// - Windows 按 Win+D / 点右下角「显示桌面」：小窗被一起最小化了，它又不在任务栏上，就再也找不回来。
/// - 拔掉外接显示器、改了分辨率或缩放：小窗留在已经不存在的屏幕上。
/// - Windows 上透明窗口的网页进程崩了（睡眠唤醒、显卡驱动重置后偶尔会）：窗口还在，但整个是透明的。
fn guard_widget(app: &AppHandle) {
    #[cfg_attr(not(windows), allow(unused_variables))]
    let (on, rect, folded, pinned) = {
        let st = app.state::<AppState>();
        let s = st.settings.lock().unwrap();
        (s.widget_on, s.widget_rect.clone(), s.widget_folded, s.widget_top)
    };
    let Some(w) = app.get_webview_window("widget") else { return };
    if !on {
        return;
    }
    if w.is_minimized().unwrap_or(false) {
        restore_no_focus(&w);
        return;
    }
    if !w.is_visible().unwrap_or(true) {
        // Mac 上看不见多半是整个软件被隐藏了（⌘H），那是用户自己要的；Windows 上没有别的情况会这样
        #[cfg(not(target_os = "macos"))]
        let _ = w.show();
        return;
    }
    // 窗口有没有一块还在某个屏幕上（至少露出 40×20）
    if let (Ok(p), Ok(sz)) = (w.outer_position(), w.outer_size()) {
        let mons = w.available_monitors().unwrap_or_default();
        let seen = mons.iter().any(|m| {
            let (mp, ms) = (m.position(), m.size());
            let x0 = p.x.max(mp.x);
            let x1 = (p.x + sz.width as i32).min(mp.x + ms.width as i32);
            let y0 = p.y.max(mp.y);
            let y1 = (p.y + sz.height as i32).min(mp.y + ms.height as i32);
            x1 - x0 >= (sz.width as i32).min(40) && y1 - y0 >= 20
        });
        if !mons.is_empty() && !seen {
            // 记下的位置也不在屏幕上时，place_widget 会放回主屏幕右上角；收成竖边时只挪位置，不改大小
            place_widget(&w, if folded { &[] } else { &rect });
            return;
        }
    }
    #[cfg(windows)]
    {
        let stale = WIDGET_PING.lock().unwrap().map(|t| t.elapsed() > Duration::from_secs(180)).unwrap_or(false);
        if stale {
            *WIDGET_PING.lock().unwrap() = Some(std::time::Instant::now());
            let _ = w.reload();
        }
        win_desktop::raise_on_desktop(&w, pinned);
    }
}

/// 把最小化的小窗放回来，不抢走正在打字的窗口的焦点
fn restore_no_focus(w: &tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        if win_desktop::show_no_activate(w) {
            return;
        }
    }
    let _ = w.unminimize();
}

#[cfg(windows)]
mod win_desktop {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowLongW, SetWindowPos, ShowWindowAsync, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, SWP_ASYNCWINDOWPOS,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE, WS_EX_TOPMOST,
    };

    fn hwnd(w: &tauri::WebviewWindow) -> Option<HWND> {
        w.hwnd().ok().map(|h| h.0 as HWND)
    }

    pub fn show_no_activate(w: &tauri::WebviewWindow) -> bool {
        let Some(h) = hwnd(w) else { return false };
        unsafe { ShowWindowAsync(h, SW_SHOWNOACTIVATE) };
        true
    }

    static ON_DESKTOP: AtomicBool = AtomicBool::new(false);

    /// 「显示桌面」（Win+D）会把桌面本身提到所有普通窗口上面，小窗没关、也没最小化，只是被桌面盖住了；
    /// 普通窗口自己提不上来，只有「最前面」那一层盖得过。所以看桌面的时候临时放到最前面，
    /// 换到别的窗口时再放回普通那一层、排在那个窗口后面，不挡着人。用户自己钉在最前面的（pinned）不动。
    pub fn raise_on_desktop(w: &tauri::WebviewWindow, pinned: bool) {
        let fg = unsafe { GetForegroundWindow() };
        let Some(h) = hwnd(w) else { return };
        // 没有前台窗口（正在切换）、点的是小窗自己：保持现在的样子
        if fg.is_null() || fg == h {
            return;
        }
        let mut buf = [0u16; 32];
        let n = unsafe { GetClassNameW(fg, buf.as_mut_ptr(), buf.len() as i32) };
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        // 点了任务栏：可能还在看桌面，也先不动
        if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
            return;
        }
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        if class == "WorkerW" || class == "Progman" {
            if !ON_DESKTOP.swap(true, Ordering::Relaxed) {
                unsafe { SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, flags) };
            }
        } else if ON_DESKTOP.swap(false, Ordering::Relaxed) && !pinned {
            unsafe {
                SetWindowPos(h, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                // 排到正在用的窗口后面；那个窗口自己就在最前面那层的话不用排（跟着它会又变成最前面）
                if GetWindowLongW(fg, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0 {
                    SetWindowPos(h, fg, 0, 0, 0, 0, flags);
                }
            }
        }
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "随手记", false, None::<&str>)?;
    let capture = MenuItem::with_id(app, "capture", "记一条", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "打开随手记", true, None::<&str>)?;
    let autostart = app.state::<AppState>().settings.lock().unwrap().autostart;
    let auto = CheckMenuItem::with_id(app, "autostart", "开机自动启动", true, autostart, None::<&str>)?;
    let widget_on = app.state::<AppState>().settings.lock().unwrap().widget_on;
    let widget = CheckMenuItem::with_id(app, "widget", "桌面小窗", true, widget_on, None::<&str>)?;
    let wrap = MenuItem::with_id(app, "wrapup", "下班收尾", true, None::<&str>)?;
    let report = MenuItem::with_id(app, "report", "写日报", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出（退出后不再提醒）", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&status, &sep1, &capture, &open, &wrap, &report, &widget, &auto, &sep2, &quit])?;
    {
        let st = app.state::<AppState>();
        *st.tray_status.lock().unwrap() = Some(status);
        *st.tray_auto.lock().unwrap() = Some(auto);
        *st.tray_widget.lock().unwrap() = Some(widget);
    }
    let mut b = TrayIconBuilder::with_id("main")
        .tooltip("随手记")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "capture" => show_capture(app),
            "open" => show_main(app),
            "wrapup" => {
                let _ = open_wrapup(app);
            }
            "report" => {
                show_main(app);
                let _ = app.emit_to("main", "open-view", "report");
            }
            "widget" => {
                let on = !app.state::<AppState>().settings.lock().unwrap().widget_on;
                let _ = set_widget(app, Some(on), None);
            }
            "autostart" => {
                let on = !app.state::<AppState>().settings.lock().unwrap().autostart;
                let _ = set_autostart(app, on);
            }
            "quit" => {
                save_widget_rect(app);
                app.exit(0)
            }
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
    update_tray(app);
    Ok(())
}

/// 打开或关掉开机自动启动：设置、系统、托盘菜单里的勾一起改
fn set_autostart(app: &AppHandle, on: bool) -> R<()> {
    let al = app.autolaunch();
    let r = if on { al.enable() } else { al.disable() };
    let st = app.state::<AppState>();
    {
        let mut s = st.settings.lock().unwrap();
        s.autostart = on;
        settings::save(&st.settings_path, &s)?;
    }
    let auto = st.tray_auto.lock().unwrap().clone();
    if let Some(item) = auto {
        let _ = item.set_checked(on);
    }
    let _ = app.emit("settings-changed", ());
    r.map_err(|e| format!("系统没让改开机启动：{e}"))
}

/// 注册好的快捷键各是做什么的：(快捷键 id, capture / main / widget)
static HOTKEYS: Mutex<Vec<(u32, &'static str)>> = Mutex::new(Vec::new());

/// 注册三个快捷键：记一条、打开主窗口、桌面小窗（后两个空着就不用）。
/// 能注册的都注册上，有注册不上的返回第一个原因。
fn register_hotkeys(app: &AppHandle, capture: &str, main: &str, widget: &str) -> R<()> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut map: Vec<(u32, &'static str)> = Vec::new();
    let mut err: Option<String> = None;
    for (k, act, label) in [(capture, "capture", "记一条"), (main, "main", "打开主窗口"), (widget, "widget", "桌面小窗")] {
        let k = k.trim();
        if k.is_empty() {
            continue;
        }
        let r = k
            .parse::<Shortcut>()
            .map_err(|e| format!("「{label}」的快捷键 {k} 认不出来：{e}"))
            .and_then(|sc| {
                if map.iter().any(|(id, _)| *id == sc.id()) {
                    return Err(format!("「{label}」的快捷键 {k} 和别的快捷键重复了"));
                }
                gs.register(sc).map_err(|e| format!("「{label}」的快捷键 {k} 没能启用，可能被别的软件占用了：{e}"))?;
                Ok(sc.id())
            });
        match r {
            Ok(id) => map.push((id, act)),
            Err(e) => {
                err.get_or_insert(e);
            }
        }
    }
    *HOTKEYS.lock().unwrap() = map;
    err.map_or(Ok(()), Err)
}

fn on_hotkey(app: &AppHandle, id: u32) {
    let act = HOTKEYS.lock().unwrap().iter().find(|(i, _)| *i == id).map(|(_, a)| *a).unwrap_or("capture");
    match act {
        "main" => {
            let shown = app.get_webview_window("main").map(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false)).unwrap_or(false);
            if shown {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            } else {
                show_main(app);
            }
        }
        "widget" => {
            let on = !app.state::<AppState>().settings.lock().unwrap().widget_on;
            let _ = set_widget(app, Some(on), None);
            if on {
                if let Some(w) = app.get_webview_window("widget") {
                    let _ = w.set_focus();
                }
            }
        }
        _ => show_capture(app),
    }
}

fn zoom(app: &AppHandle) -> f64 {
    settings::zoom_of(&app.state::<AppState>().settings.lock().unwrap().font_size)
}

/// 外观：字号（整个页面按比例缩放）、浅色 / 深色（窗口标题栏也跟着变）
fn apply_look(app: &AppHandle) {
    let (z, theme) = {
        let st = app.state::<AppState>();
        let s = st.settings.lock().unwrap();
        (settings::zoom_of(&s.font_size), s.theme.clone())
    };
    let theme = match theme.as_str() {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    };
    for label in ["main", "capture", "reminder", "widget"] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.set_zoom(z);
            let _ = w.set_theme(theme);
        }
    }
}

// ---------- AI ----------

/// 要用的 AI 服务商：当前的，加上备用的（只算填了 Key 的）
fn ai_cfgs(s: &settings::Settings) -> Vec<settings::ProviderCfg> {
    let mut order = vec![s.provider.clone()];
    if !s.fallback.is_empty() && s.fallback != s.provider {
        order.push(s.fallback.clone());
    }
    order
        .iter()
        .filter_map(|k| s.providers.get(k))
        .filter(|c| !c.api_key.trim().is_empty())
        .cloned()
        .collect()
}

fn spawn_ai(app: &AppHandle, id: i64) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { run_ai(app, id).await });
}

async fn run_ai(app: AppHandle, id: i64) {
    let st = app.state::<AppState>();
    let (raw, s, examples, fixed_cat, recorded) = {
        let db = st.db.lock().unwrap();
        let Ok(Some(it)) = db::get(&db, id) else { return };
        if !matches!(it.ai_status.as_str(), "pending" | "failed" | "nokey") {
            return;
        }
        let _ = db::mark_ai_attempt(&db, id, now());
        let ex = db::recent_corrections(&db, 10).unwrap_or_default();
        // 已经有分类（在某个分类下记的、或整理前手动改过）：保留，不让 AI 改
        let fixed = (!it.category.is_empty()).then(|| it.category.clone());
        (it.raw, st.settings.lock().unwrap().clone(), ex, fixed, parse_dt(&it.created_at))
    };
    let cfgs = ai_cfgs(&s);
    if cfgs.is_empty() {
        {
            let db = st.db.lock().unwrap();
            let _ = db::set_ai_status(&db, id, "nokey");
        }
        emit_changed(&app);
        return;
    }
    // 「明天」「下周三」按记下来的那一刻算：断网后隔天重试、过几天才填 AI Key，日期也不会跟着往后跑
    let t = recorded.unwrap_or_else(now);
    let hint = timeparse::describe(&timeparse::parse(&raw, t));
    for cfg in &cfgs {
        match ai::organize(cfg, &raw, t, &s.categories, &hint, &examples).await {
            Ok(out) => {
                let (parsed, confident) = ai::to_parsed(&out);
                // 重复的待办（「每月 5 号对账」）按本地规则排时间，AI 只整理标题和分类
                let local = timeparse::parse(&raw, t);
                let (parsed, confident) = if local.repeat.is_some() { (local, true) } else { (parsed, confident) };
                let plan = timeparse::plan_with(&parsed, t, s.no_time_today);
                let category = match &fixed_cat {
                    Some(c) => c.clone(),
                    None if s.categories.contains(&out.category) => out.category.clone(),
                    None => String::new(),
                };
                let title = match out.title.trim() {
                    "" => timeparse::clean_title(&raw, t).chars().take(60).collect(),
                    x => ai_title(x, &raw, t),
                };
                {
                    let db = st.db.lock().unwrap();
                    let _ = db::apply_ai(&db, id, &title, out.note.trim(), &category, &plan, !confident || plan.defaulted);
                    // 原话说了「比较重要」「不急」：标上优先级（自己设过的不动）
                    let p = timeparse::prio_of(&raw).or(match out.priority.trim() {
                        "high" => Some("high"),
                        "low" => Some("low"),
                        _ => None,
                    });
                    if let Some(p) = p {
                        let _ = db.execute("UPDATE items SET prio = ?2 WHERE id = ?1 AND prio = ''", rusqlite::params![id, p]);
                    }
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

/// AI 给的标题：万一还带着时间、「提醒我」，再用本地规则去一遍。
/// 只在原话里也有时间时才去时间话，免得把「3 号楼」之类误删
fn ai_title(title: &str, raw: &str, t: NaiveDateTime) -> String {
    let p = timeparse::parse(raw, t);
    let cleaned = if p.date.is_some() || p.time.is_some() || p.repeat.is_some() {
        timeparse::clean_title(title, t)
    } else {
        timeparse::strip_filler(title)
    };
    cleaned.chars().take(60).collect()
}

// ---------- 定时检查 ----------

/// 到了弹简报的时间、又没超过 5 个小时（设在晚上的，到零点为止；不能直接拿时刻相加，过了 24 点会绕回凌晨）
fn brief_window(t: NaiveDateTime, at: chrono::NaiveTime) -> bool {
    let start = t.date().and_time(at);
    t >= start && t < start + chrono::Duration::hours(5)
}

fn tick(app: &AppHandle) {
    let st = app.state::<AppState>();
    let t = now();
    let (mon, fri, brief_on, wrap, brief_at) = {
        let s = st.settings.lock().unwrap();
        (
            s.plan_monday,
            s.plan_friday,
            s.brief_on,
            (s.wrapup_on, wrapup::parse_time(&s.wrapup_time), s.wrapup_weekend),
            chrono::NaiveTime::parse_from_str(&s.brief_time, "%H:%M").unwrap_or(chrono::NaiveTime::from_hms_opt(10, 0, 0).unwrap()),
        )
    };
    run_daily_backup(app, t);
    save_widget_rect(app);
    let (fired, retry) = {
        let db = st.db.lock().unwrap();
        let due = db::due_to_fire(&db, t).unwrap_or_default();
        for it in &due {
            let next = timeparse::repeat_after_fire(it.kind, it.due_at.as_deref().and_then(parse_dt), t);
            let _ = db::mark_fired(&db, it.id, next, t);
        }
        let _ = plan::ensure_carry(&db, t);
        // 周五的回顾并进下班收尾，不单独弹
        let prompted = plan::fire_prompts(&db, t, mon, fri && !wrapup::covers_week_end(t, wrap.0, wrap.1)).unwrap_or(false);
        // 下班收尾（自检时不按时间弹，由自检自己打开）
        let wrap = selftest_path().is_none() && wrapup::check(&db, t, wrap.0, wrap.1, wrap.2, fri).unwrap_or(false);
        let prompted = prompted || wrap;
        (!due.is_empty() || prompted, db::pending_ai(&db, t).unwrap_or_default())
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
    // 有 AI 的话，隔一阵在后台重新判断优先级、给待安排排日子（有新的、改过的待办时）
    kick_advise(app);
    // 每天到点（默认 10:00）以后第一次检查时生成今日简报和洞察，有事要说就弹出来（过了 5 个小时才开机就不弹了）
    // 自检时不按时间弹（弹窗会抢焦点、在后台重写简报，打乱正在点的界面），简报由自检自己调用
    if brief_on && selftest_path().is_none() && brief_window(t, brief_at) {
        let key = format!("brief-state:{}", t.date());
        let fresh = {
            let db = st.db.lock().unwrap();
            let none = assist::kv_get(&db, &key).ok().flatten().is_none();
            if none {
                let _ = assist::kv_set(&db, &key, "making");
            }
            none
        };
        if fresh {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                // 「今天」页正在写简报的话等它写完，再按 9 点的情况重写一遍
                for _ in 0..60 {
                    if !BRIEF_MAKING.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                // 先让 AI 判断好优先级、排好日子、写好每周洞察，弹出来的才是新的
                let monday = now().weekday() == chrono::Weekday::Mon;
                prio_ai(&app, false).await;
                sugg_ai(&app, false).await;
                if monday {
                    week_ai(&app, false).await;
                }
                let (worth, _) = make_brief(&app).await;
                let worth = worth || {
                    let st = app.state::<AppState>();
                    let a = advise_alert(&st);
                    a.overload.is_some() || a.sugg > 0 || !a.high.is_empty() || (monday && !a.week.is_empty())
                };
                {
                    let st = app.state::<AppState>();
                    let db = st.db.lock().unwrap();
                    let _ = assist::kv_set(&db, &key, if worth { "alert" } else { "skip" });
                }
                emit_changed(&app);
                if worth {
                    ping_reminder(&app);
                }
            });
        }
    }
}

// ---------- 备份 ----------

fn backup_dir(st: &AppState) -> PathBuf {
    let d = st.settings.lock().unwrap().backup_dir.trim().to_string();
    if d.is_empty() {
        st.data_dir.join("backups")
    } else {
        PathBuf::from(d)
    }
}

/// 附件放在哪里
fn att_root(st: &AppState) -> PathBuf {
    st.data_dir.join("attachments")
}

fn snapshot(st: &AppState) -> backup::Snapshot {
    let s = st.settings.lock().unwrap();
    backup::Snapshot { categories: s.categories.clone(), plan_sections: s.plan_sections.clone() }
}

/// 每天第一次检查时自动备份（今天已经有了就什么都不做）
fn run_daily_backup(app: &AppHandle, t: NaiveDateTime) {
    let st = app.state::<AppState>();
    let dir = backup_dir(&st);
    let snap = snapshot(&st);
    let r = {
        let db = st.db.lock().unwrap();
        backup::daily(&db, &dir, t, &snap)
    };
    // 新备份了一份：附件也同步过去
    if let Ok(Some(_)) = &r {
        detail::mirror(&att_root(&st), &dir.join("附件"));
    }
    let mut err = st.backup_error.lock().unwrap();
    match r {
        Ok(_) => *err = None,
        Err(e) => {
            if err.is_none() {
                eprintln!("自动备份失败：{e}");
            }
            *err = Some(format!("{e}（{}）", dir.display()));
        }
    }
}

#[derive(Serialize)]
struct BackupState {
    dir: String,
    /// 用的是默认文件夹
    default_dir: bool,
    list: Vec<backup::BackupInfo>,
    error: Option<String>,
}

#[tauri::command]
fn backup_state(st: State<AppState>) -> BackupState {
    let dir = backup_dir(&st);
    BackupState {
        default_dir: st.settings.lock().unwrap().backup_dir.trim().is_empty(),
        list: backup::list(&dir),
        dir: dir.to_string_lossy().to_string(),
        error: st.backup_error.lock().unwrap().clone(),
    }
}

/// 现在备份一份
#[tauri::command]
fn backup_now(st: State<AppState>) -> R<backup::BackupInfo> {
    let dir = backup_dir(&st);
    let snap = snapshot(&st);
    let p = {
        let db = st.db.lock().unwrap();
        backup::manual(&db, &dir, now(), "manual", &snap)?
    };
    detail::mirror(&att_root(&st), &dir.join("附件"));
    *st.backup_error.lock().unwrap() = None;
    backup::inspect(&p)
}

/// 选一个备份文件（比如从旧电脑拷过来的），先看看里面有什么，确认后再恢复
#[tauri::command]
async fn backup_pick_file(app: AppHandle) -> R<Option<backup::BackupInfo>> {
    let dir = backup_dir(&app.state::<AppState>());
    let Some(f) = app.dialog().file().add_filter("随手记数据", &["db"]).set_directory(dir).blocking_pick_file() else {
        return Ok(None);
    };
    let p = f.into_path().map_err(es)?;
    backup::inspect(&p).map(Some)
}

/// 用备份替换现在的数据。替换前先把现在的备份一份（「恢复前」），恢复错了还能恢复回来。
#[tauri::command]
fn backup_restore(app: AppHandle, st: State<AppState>, path: String) -> R<String> {
    let src = PathBuf::from(&path);
    let info = backup::inspect(&src)?;
    let dir = backup_dir(&st);
    let snap = snapshot(&st);
    // 要恢复的文件就在备份文件夹里时，先复制出来：恢复前的那份备份不会碰到它
    let got = {
        let mut db = st.db.lock().unwrap();
        backup::manual(&db, &dir, now(), "before", &snap)?;
        backup::restore(&mut db, &src)?
    };
    // 备份文件旁边的「附件」文件夹里有、这台电脑上没有的附件，复制回来（换电脑时用）
    if let Some(parent) = src.parent() {
        detail::mirror(&parent.join("附件"), &att_root(&st));
    }
    // 备份里的分类、周计划栏目，现在没有的补上
    if let Some(g) = got {
        let mut s = st.settings.lock().unwrap();
        for c in g.categories {
            if !s.categories.contains(&c) {
                s.categories.push(c);
            }
        }
        for c in g.plan_sections {
            if !s.plan_sections.contains(&c) {
                s.plan_sections.push(c);
            }
        }
        settings::save(&st.settings_path, &s)?;
    }
    let _ = app.emit("settings-changed", ());
    emit_changed(&app);
    Ok(format!("已恢复到 {} 的数据：{} 条待办，其中 {} 条没完成。恢复前的数据也备份了一份。", info.at.get(..16).unwrap_or(&info.at), info.items, info.open))
}

/// 把备份放到别的文件夹（比如网盘同步的文件夹）。reset 改回默认的。
#[tauri::command]
async fn backup_choose_dir(app: AppHandle, reset: bool) -> R<bool> {
    let st = app.state::<AppState>();
    let new = if reset {
        String::new()
    } else {
        let Some(f) = app.dialog().file().set_directory(backup_dir(&st)).blocking_pick_folder() else {
            return Ok(false);
        };
        let p = f.into_path().map_err(es)?;
        // 试一下能不能写
        let probe = p.join(".quicknote-probe");
        std::fs::write(&probe, b"ok").map_err(|e| format!("这个文件夹写不进去：{e}"))?;
        let _ = std::fs::remove_file(&probe);
        p.to_string_lossy().to_string()
    };
    {
        let mut s = st.settings.lock().unwrap();
        s.backup_dir = new;
        settings::save(&st.settings_path, &s)?;
    }
    // 新文件夹里马上有一份
    run_daily_backup(&app, now());
    let _ = app.emit("settings-changed", ());
    Ok(true)
}

fn open_in_files(path: &std::path::Path, select: bool) -> R<()> {
    use std::process::Command;
    #[cfg(target_os = "windows")]
    let r = if select {
        Command::new("explorer").arg(format!("/select,{}", path.display())).spawn()
    } else {
        Command::new("explorer").arg(path).spawn()
    };
    #[cfg(target_os = "macos")]
    let r = if select { Command::new("open").arg("-R").arg(path).spawn() } else { Command::new("open").arg(path).spawn() };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = Command::new("xdg-open").arg(if select { path.parent().unwrap_or(path) } else { path }).spawn();
    r.map(|_| ()).map_err(|e| format!("打不开文件夹：{e}"))
}

#[tauri::command]
fn backup_open_dir(st: State<AppState>) -> R<()> {
    let dir = backup_dir(&st);
    std::fs::create_dir_all(&dir).map_err(es)?;
    open_in_files(&dir, false)
}

/// 在文件夹里显示某个文件（导出完点「打开所在文件夹」）
#[tauri::command]
fn reveal_path(path: String) -> R<()> {
    open_in_files(std::path::Path::new(&path), true)
}

#[derive(Serialize)]
struct Exported {
    path: String,
    count: usize,
}

/// 导出成 Excel（xlsx）或 CSV。先问保存到哪里，默认放在「下载」文件夹。
#[tauri::command]
async fn export_data(app: AppHandle, format: String) -> R<Option<Exported>> {
    let ext = if format == "csv" { "csv" } else { "xlsx" };
    let name = format!("随手记导出-{}.{ext}", now().format("%Y-%m-%d"));
    let mut d = app.dialog().file().set_file_name(&name).add_filter(if ext == "csv" { "CSV" } else { "Excel" }, &[ext]);
    if let Ok(dir) = app.path().download_dir() {
        d = d.set_directory(dir);
    }
    let Some(f) = d.blocking_save_file() else { return Ok(None) };
    let mut p = f.into_path().map_err(es)?;
    if p.extension().and_then(|e| e.to_str()) != Some(ext) {
        p.set_extension(ext);
    }
    let st = app.state::<AppState>();
    let db = st.db.lock().unwrap();
    let count = if ext == "csv" { export::write_csv(&db, &p)? } else { export::write_xlsx(&db, &p)? };
    Ok(Some(Exported { path: p.to_string_lossy().to_string(), count }))
}

// ---------- 备注、子任务、附件 ----------

#[derive(Serialize)]
struct Detail {
    item: db::Item,
    subtasks: Vec<detail::Subtask>,
    attachments: Vec<detail::Attachment>,
    /// 0.23.0：跟进记录（时间线）
    logs: Vec<follow::Log>,
}

#[tauri::command]
fn item_detail(st: State<AppState>, id: i64) -> R<Detail> {
    let root = att_root(&st);
    let db = st.db.lock().unwrap();
    Ok(Detail {
        item: db::get(&db, id).map_err(es)?.ok_or("找不到这条待办")?,
        subtasks: detail::subtasks(&db, id).map_err(es)?,
        attachments: detail::attachments(&db, &root, id).map_err(es)?,
        logs: follow::logs(&db, id).map_err(es)?,
    })
}

// ---------- 0.23.0：已跟进、跟进记录（0.26.0 起等回复并进已跟进） ----------

fn next_arg(next: &str) -> R<NaiveDateTime> {
    let n = parse_dt(next).ok_or("下次时间不对")?;
    if n.date() < now().date() {
        return Err("不能选已经过去的日子".into());
    }
    Ok(n)
}

/// 已跟进：记一笔（text 可以空），next 那天再看
#[tauri::command]
fn follow_up(app: AppHandle, st: State<AppState>, id: i64, next: String, text: String, mark: Option<String>) -> R<db::Item> {
    let n = next_arg(&next)?;
    let item = {
        let db = st.db.lock().unwrap();
        let t = now();
        follow::follow_up(&db, id, n, &text, mark.as_deref().unwrap_or(""), t).map_err(es)?;
        db::get(&db, id).map_err(es)?.ok_or("这条待办已经不在了")?
    };
    emit_changed(&app);
    Ok(item)
}

/// 对方回了：去掉「等客户 / 等内部」标记
#[tauri::command]
fn stop_wait(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        follow::stop_wait(&db, id, now()).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

/// 详情里随手加一条跟进记录（不改时间）
#[tauri::command]
fn log_add(app: AppHandle, st: State<AppState>, item_id: i64, text: String) -> R<i64> {
    if text.trim().is_empty() {
        return Err("记录是空的".into());
    }
    let id = {
        let db = st.db.lock().unwrap();
        follow::add(&db, item_id, "note", &text, now()).map_err(es)?
    };
    emit_changed(&app);
    Ok(id)
}

#[tauri::command]
fn log_edit(app: AppHandle, st: State<AppState>, id: i64, text: String) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        if text.trim().is_empty() {
            follow::delete(&db, id).map_err(es)?;
        } else {
            follow::edit(&db, id, &text).map_err(es)?;
        }
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn log_delete(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        follow::delete(&db, id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn set_note(app: AppHandle, st: State<AppState>, id: i64, note: String) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        db::set_note(&db, id, &note).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn sub_add(app: AppHandle, st: State<AppState>, item_id: i64, texts: Vec<String>, after: Option<i64>) -> R<Vec<i64>> {
    let ids = {
        let db = st.db.lock().unwrap();
        db::get(&db, item_id).map_err(es)?.ok_or("找不到这条待办")?;
        detail::sub_add(&db, item_id, &texts, after, now()).map_err(es)?
    };
    emit_changed(&app);
    Ok(ids)
}

/// 勾掉或取消一个子任务。返回这条待办的子任务是不是全做完了
#[tauri::command]
fn sub_toggle(app: AppHandle, st: State<AppState>, id: i64, done: bool) -> R<bool> {
    let all = {
        let db = st.db.lock().unwrap();
        detail::sub_set_done(&db, id, done).map_err(es)?;
        let item: i64 = db.query_row("SELECT item_id FROM subtasks WHERE id = ?1", [id], |r| r.get(0)).map_err(es)?;
        detail::subtasks(&db, item).map_err(es)?.iter().all(|s| s.done)
    };
    emit_changed(&app);
    Ok(all)
}

#[tauri::command]
fn sub_edit(app: AppHandle, st: State<AppState>, id: i64, text: String) -> R<()> {
    if text.trim().is_empty() {
        return Err("内容不能是空的".into());
    }
    {
        let db = st.db.lock().unwrap();
        detail::sub_edit(&db, id, &text).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn sub_delete(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        detail::sub_delete(&db, id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

fn add_paths(app: &AppHandle, item_id: i64, paths: &[PathBuf]) -> R<Vec<detail::Attachment>> {
    let st = app.state::<AppState>();
    let root = att_root(&st);
    let mut out = Vec::new();
    let mut errs = Vec::new();
    {
        let db = st.db.lock().unwrap();
        db::get(&db, item_id).map_err(es)?.ok_or("找不到这条待办")?;
        for p in paths {
            match detail::add_file(&db, &root, item_id, p, now()) {
                Ok(a) => out.push(a),
                Err(e) => errs.push(e),
            }
        }
    }
    emit_changed(app);
    if out.is_empty() && !errs.is_empty() {
        return Err(errs.join("；"));
    }
    Ok(out)
}

/// 点「添加文件」：选一个或几个文件
#[tauri::command]
async fn attach_pick(app: AppHandle, item_id: i64) -> R<Vec<detail::Attachment>> {
    let mut d = app.dialog().file();
    if let Ok(dir) = app.path().document_dir() {
        d = d.set_directory(dir);
    }
    let Some(files) = d.blocking_pick_files() else { return Ok(vec![]) };
    let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.into_path().ok()).collect();
    add_paths(&app, item_id, &paths)
}

/// 把文件拖进来
#[tauri::command]
fn attach_paths(app: AppHandle, item_id: i64, paths: Vec<String>) -> R<Vec<detail::Attachment>> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    add_paths(&app, item_id, &paths)
}

/// 粘贴截图：data 是图片内容的 base64
#[tauri::command]
fn attach_image(app: AppHandle, st: State<AppState>, item_id: i64, name: Option<String>, data: String) -> R<detail::Attachment> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|_| "图片数据不对")?;
    let t = now();
    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("截图 {}.png", t.format("%m-%d %H%M%S")));
    let a = {
        let db = st.db.lock().unwrap();
        db::get(&db, item_id).map_err(es)?.ok_or("找不到这条待办")?;
        detail::add_bytes(&db, &att_root(&st), item_id, &name, &bytes, t)?
    };
    emit_changed(&app);
    Ok(a)
}

/// 图片附件的缩略图（data URL）
#[tauri::command]
fn attachment_thumb(st: State<AppState>, id: i64) -> R<String> {
    use base64::Engine;
    let (p, name) = {
        let db = st.db.lock().unwrap();
        detail::path_of(&db, &att_root(&st), id).map_err(es)?.ok_or("找不到这个附件")?
    };
    if !detail::is_image(&name) {
        return Err("不是图片".into());
    }
    let meta = std::fs::metadata(&p).map_err(|_| "找不到文件")?;
    if meta.len() > 20 * 1024 * 1024 {
        return Err("图片太大，点开看".into());
    }
    let data = std::fs::read(&p).map_err(es)?;
    let ext = name.rsplit('.').next().unwrap_or("png").to_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => "image/png",
    };
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(data)))
}

/// 用系统默认的软件打开附件（reveal：在文件夹里显示）
#[tauri::command]
fn attachment_open(st: State<AppState>, id: i64, reveal: bool) -> R<()> {
    let (p, _) = {
        let db = st.db.lock().unwrap();
        detail::path_of(&db, &att_root(&st), id).map_err(es)?.ok_or("找不到这个附件")?
    };
    if !p.exists() {
        return Err("文件找不到了（可能被删了，或者是在别的电脑上加的）".into());
    }
    if reveal {
        return open_in_files(&p, true);
    }
    use std::process::Command;
    #[cfg(target_os = "windows")]
    let r = {
        use std::os::windows::process::CommandExt;
        Command::new("cmd").raw_arg(format!("/C start \"\" \"{}\"", p.display())).creation_flags(0x0800_0000).spawn()
    };
    #[cfg(target_os = "macos")]
    let r = Command::new("open").arg(&p).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = Command::new("xdg-open").arg(&p).spawn();
    r.map(|_| ()).map_err(|e| format!("打不开：{e}"))
}

#[tauri::command]
fn attachment_delete(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        detail::delete_attachment(&db, &att_root(&st), id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

// ---------- 开机启动、托盘 ----------

#[derive(Serialize)]
struct AutostartState {
    /// 设置里打开了
    on: bool,
    /// 系统里真的登记上了
    enabled: bool,
}

#[tauri::command]
fn autostart_state(app: AppHandle) -> AutostartState {
    let on = app.state::<AppState>().settings.lock().unwrap().autostart;
    AutostartState { on, enabled: app.autolaunch().is_enabled().unwrap_or(false) }
}

#[tauri::command]
fn autostart_set(app: AppHandle, on: bool) -> R<AutostartState> {
    set_autostart(&app, on)?;
    Ok(autostart_state(app))
}

/// 提醒窗口要不要显示「随手记还在后台运行」
#[tauri::command]
fn tray_hint(st: State<AppState>) -> bool {
    *st.tray_hint.lock().unwrap()
}

#[tauri::command]
fn tray_hint_ok(app: AppHandle, st: State<AppState>) {
    *st.tray_hint.lock().unwrap() = false;
    let _ = app.emit("items-changed", ());
}

// ---------- 今日简报 ----------

#[derive(Serialize, serde::Deserialize, Clone)]
struct BriefText {
    text: String,
    ai: bool,
    at: String,
    /// 写的时候简报说到的那些事（见 Facts::signature）
    #[serde(default)]
    sig: String,
}

fn brief_key(day: NaiveDate) -> String {
    format!("brief:{day}")
}

static BRIEF_MAKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 生成今天的简报并存起来（有 AI 用 AI 写，没有就用本地拼的句子）。
/// 返回（有没有值得弹出来说的事, 这次有没有写好存起来）；别处正在写时直接返回。
async fn make_brief(app: &AppHandle) -> (bool, bool) {
    use std::sync::atomic::Ordering;
    let st = app.state::<AppState>();
    let t = now();
    let s = st.settings.lock().unwrap().clone();
    let facts = {
        let db = st.db.lock().unwrap();
        match assist::facts(&db, t, s.stale_days) {
            Ok(f) => f,
            Err(_) => return (false, false),
        }
    };
    let worth = facts.worth_telling() || (t.weekday() == chrono::Weekday::Mon && facts.plan_total == 0);
    if BRIEF_MAKING.swap(true, Ordering::SeqCst) {
        return (worth, false);
    }
    let mut out = BriefText { text: assist::local_text(&facts, t), ai: false, at: timeparse::fmt_dt(t), sig: facts.signature() };
    let cfgs = ai_cfgs(&s);
    if !cfgs.is_empty() {
        let (sys, user) = assist::brief_prompt(&facts, t);
        match ai::chat_any(&cfgs, &sys, &user, 0.5, 30).await {
            Ok(text) => {
                if let Some(c) = assist::clean_brief(&text) {
                    out.text = c;
                    out.ai = true;
                }
            }
            Err(e) => eprintln!("简报 AI 失败：{e}"),
        }
    }
    {
        let db = st.db.lock().unwrap();
        let _ = assist::kv_set(&db, &brief_key(t.date()), &serde_json::to_string(&out).unwrap_or_default());
    }
    BRIEF_MAKING.store(false, Ordering::SeqCst);
    ensure_focus(app).await;
    (worth, true)
}

#[derive(Serialize)]
struct BriefOut {
    facts: assist::Facts,
    text: String,
    ai: bool,
    at: Option<String>,
    /// AI 正在写，等一下会刷新
    making: bool,
}

fn brief_now(app: &AppHandle) -> R<BriefOut> {
    let st = app.state::<AppState>();
    let t = now();
    let (stale, has_ai) = {
        let s = st.settings.lock().unwrap();
        (s.stale_days, !ai_cfgs(&s).is_empty())
    };
    let (facts, cached) = {
        let db = st.db.lock().unwrap();
        let f = assist::facts(&db, t, stale).map_err(es)?;
        let c = assist::kv_get(&db, &brief_key(t.date()))
            .map_err(es)?
            .and_then(|v| serde_json::from_str::<BriefText>(&v).ok());
        (f, c)
    };
    Ok(match cached {
        // AI 写的：事情变了、又过了一小时以上，标成过时（daily_brief 会在后台重写）
        Some(c) if c.ai => {
            let old = parse_dt(&c.at).map(|a| t - a > chrono::Duration::minutes(60)).unwrap_or(true);
            let stale = old && c.sig != facts.signature() && has_ai;
            BriefOut { facts, text: c.text, ai: true, at: if stale { None } else { Some(c.at) }, making: stale }
        }
        // 本地拼的句子：每次按现在的情况重新拼。有 AI 的话让 AI 重写（上次没写成的，半小时后再试）
        Some(c) => {
            let retry = has_ai && parse_dt(&c.at).map(|a| t - a > chrono::Duration::minutes(30)).unwrap_or(true);
            BriefOut { text: assist::local_text(&facts, t), facts, ai: false, at: if retry { None } else { Some(c.at) }, making: retry }
        }
        // 今天还没生成过
        None => BriefOut { text: assist::local_text(&facts, t), facts, ai: false, at: None, making: has_ai },
    })
}

/// 「今天」页顶上的简报。今天还没生成过就先给本地的句子，同时让 AI 在后台写，写好了会刷新。
#[tauri::command]
fn daily_brief(app: AppHandle) -> R<BriefOut> {
    let mut out = brief_now(&app)?;
    if out.at.is_none() {
        if BRIEF_MAKING.load(std::sync::atomic::Ordering::SeqCst) {
            out.making = true;
        } else {
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                if make_brief(&app2).await.1 {
                    emit_changed(&app2);
                }
            });
        }
    }
    Ok(out)
}

/// 点「刷新」：按现在的情况重新写一遍
#[tauri::command]
async fn refresh_brief(app: AppHandle) -> R<BriefOut> {
    if !make_brief(&app).await.1 {
        return Err("简报正在生成，稍等一下再点".into());
    }
    let out = brief_now(&app)?;
    emit_changed(&app);
    Ok(out)
}

#[derive(Serialize)]
struct BriefAlert {
    text: String,
    /// 今日聚焦：最该先做的一件和理由
    focus: Option<(String, String)>,
    #[serde(flatten)]
    advise: AdviseAlert,
}

/// 早上弹窗里的洞察部分
#[derive(Serialize, Default)]
struct AdviseAlert {
    /// 今天要做的（含过期、置顶）里优先级高的：(id, 标题, 理由)，最多 3 条
    high: Vec<(i64, String, String)>,
    /// 一共几条高的
    high_n: usize,
    /// 第一个排太满的日子
    overload: Option<advise::Overload>,
    /// 待安排里有几条有建议的日子
    sugg: usize,
    /// 每周洞察（周一才有）
    week: Vec<String>,
}

fn advise_alert(st: &AppState) -> AdviseAlert {
    let t = now();
    let (prio_on, max) = {
        let s = st.settings.lock().unwrap();
        (s.prio_on, s.overload_max)
    };
    let days = days_of(st);
    let db = st.db.lock().unwrap();
    let mut a = AdviseAlert::default();
    if prio_on {
        if let (Ok(rows), Ok(pm)) = (advise::open_items(&db), advise::prio_map(&db, t)) {
            let mut hi: Vec<&advise::Open> = rows
                .iter()
                .filter(|i| pm.get(&i.id).map(|p| p.level == "high").unwrap_or(false))
                .filter(|i| i.pinned || (i.kind != "none" && i.due.map(|d| d.date() <= t.date()).unwrap_or(false)))
                .collect();
            hi.sort_by_key(|i| i.due);
            a.high_n = hi.len();
            a.high = hi.iter().take(3).map(|i| (i.id, i.title.clone(), pm[&i.id].why.clone())).collect();
        }
    }
    a.overload = advise::overloads(&db, t, max, &days).ok().and_then(|o| o.into_iter().find(|x| !x.moves.is_empty()));
    a.sugg = advise::suggestions(&db, t, max, &days).map(|v| v.len()).unwrap_or(0);
    if t.weekday() == chrono::Weekday::Mon {
        a.week = match advise::load_week(&db, t).filter(|w| !w.lines.is_empty()) {
            Some(w) => w.lines,
            None => advise::week_facts(&db, t).unwrap_or_default().into_iter().map(|l| l.text).collect(),
        };
        a.week.truncate(4);
    }
    a
}

/// 提醒窗口里要显示的简报（9:00 弹出、还没点过的）
#[tauri::command]
fn brief_alert(st: State<AppState>) -> R<Option<BriefAlert>> {
    let t = now();
    let stale = st.settings.lock().unwrap().stale_days;
    let db = st.db.lock().unwrap();
    if assist::kv_get(&db, &format!("brief-state:{}", t.date())).map_err(es)?.as_deref() != Some("alert") {
        return Ok(None);
    }
    let cached = assist::kv_get(&db, &brief_key(t.date()))
        .map_err(es)?
        .and_then(|v| serde_json::from_str::<BriefText>(&v).ok())
        .map(|b| b.text);
    let text = match cached {
        Some(t) => t,
        None => assist::local_text(&assist::facts(&db, t, stale).map_err(es)?, t),
    };
    let focus = insight::load(&db, t.date()).filter(|f| !f.key.is_empty()).map(|f| (f.title, f.why));
    drop(db);
    Ok(Some(BriefAlert { text, focus, advise: advise_alert(&st) }))
}

/// 提醒窗口里简报上的按钮：open 打开「今天」；ok 知道了；view:upcoming / view:next7 / view:review 打开那一页；
/// overload:YYYY-MM-DD 照建议把那天的挪走（简报不关）
#[tauri::command]
fn brief_act(app: AppHandle, st: State<AppState>, act: String) -> R<()> {
    if let Some(day) = act.strip_prefix("overload:") {
        overload_apply(&st, day)?;
        emit_changed(&app);
        return Ok(());
    }
    if let Some(v) = act.strip_prefix("view:") {
        {
            let db = st.db.lock().unwrap();
            assist::kv_set(&db, &format!("brief-state:{}", now().date()), "done").map_err(es)?;
        }
        show_main(&app);
        let _ = app.emit("open-view", v);
        emit_changed(&app);
        return Ok(());
    }
    {
        let db = st.db.lock().unwrap();
        assist::kv_set(&db, &format!("brief-state:{}", now().date()), "done").map_err(es)?;
    }
    if act == "open" {
        show_main(&app);
        let _ = app.emit("open-view", "today");
    }
    emit_changed(&app);
    Ok(())
}

/// 记一条「跟进 IL-SLA」：今天 17:00 提醒（已经过了 16 点就一小时后），三天内不再提醒这个客户没动静
fn follow_code(db: &Connection, cats: &[String], code: &str, t: NaiveDateTime) -> R<i64> {
    let due = if t.hour() < 16 { t.date().and_hms_opt(17, 0, 0).unwrap() } else { timeparse::snooze_hour(t) };
    let title = format!("跟进 {code}");
    let plan = timeparse::plan_for(Kind::Remind, Some(due), t);
    let id = db::insert(db, &title, &title, &plan, t).map_err(es)?;
    let cat = if cats.iter().any(|c| c == "客户跟进") { "客户跟进" } else { "" };
    db.execute("UPDATE items SET ai_status = 'user', category = ?2 WHERE id = ?1", rusqlite::params![id, cat]).map_err(es)?;
    assist::dismiss(db, &format!("code:{code}"), t + chrono::Duration::days(3)).map_err(es)?;
    Ok(id)
}

/// 拖延提醒上的按钮。key：code:IL-SLA / item:12。
/// act：later 先不管（一周内不再提醒）；follow 今天跟进（记一条「跟进 IL-SLA」）；someday 放进待安排
#[tauri::command]
fn nudge_act(app: AppHandle, st: State<AppState>, key: String, act: String) -> R<Option<i64>> {
    let t = now();
    let cats = st.settings.lock().unwrap().categories.clone();
    let mut new_id = None;
    {
        let db = st.db.lock().unwrap();
        match act.as_str() {
            "later" => assist::dismiss(&db, &key, t + chrono::Duration::days(7)).map_err(es)?,
            "follow" => {
                let code = key.strip_prefix("code:").ok_or("不是客户提醒")?;
                new_id = Some(follow_code(&db, &cats, code, t)?);
            }
            "someday" => {
                let id: i64 = key.strip_prefix("item:").and_then(|v| v.parse().ok()).ok_or("不是待办提醒")?;
                db.execute(
                    "UPDATE items SET kind = 'none', due_at = NULL, next_remind_at = NULL, alerting = 0, needs_review = 0, postponed = 0, repeat_rule = '' WHERE id = ?1",
                    [id],
                )
                .map_err(es)?;
                db::keep_user_time(&db, id).map_err(es)?;
            }
            _ => return Err("不认识的操作".into()),
        }
    }
    emit_changed(&app);
    Ok(new_id)
}

// ---------- AI 洞察：优先级、超载提醒、待安排的时间建议、每周洞察（0.18.0） ----------

fn days_of(st: &AppState) -> advise::Days {
    advise::Days::from_json(&holidays::load(&st.data_dir))
}

static PRIO_MAKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SUGG_MAKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WEEK_MAKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 让 AI 判断优先级。force：不管上次什么时候判断过。返回有没有更新
async fn prio_ai(app: &AppHandle, force: bool) -> bool {
    use std::sync::atomic::Ordering;
    let st = app.state::<AppState>();
    let cfgs = ai_cfgs(&st.settings.lock().unwrap());
    if cfgs.is_empty() || PRIO_MAKING.swap(true, Ordering::SeqCst) {
        return false;
    }
    let t = now();
    let rows = {
        let db = st.db.lock().unwrap();
        if force || advise::prio_ai_due(&db, t).unwrap_or(false) {
            let r = advise::prio_batch(&db, t).unwrap_or_default();
            let _ = advise::touch_prio(&db, t);
            r
        } else {
            Vec::new()
        }
    };
    let mut ok = false;
    if !rows.is_empty() {
        let (sys, user) = advise::prio_prompt(&rows, t);
        match ai::chat_any(&cfgs, &sys, &user, 0.2, 60).await {
            Ok(text) => {
                let p = advise::parse_prio(&text, &rows, t);
                if !p.is_empty() {
                    let db = st.db.lock().unwrap();
                    ok = advise::store_prio(&db, p, t).is_ok();
                } else {
                    eprintln!("优先级 AI 没有按格式回复");
                }
            }
            Err(e) => eprintln!("优先级 AI 失败：{e}"),
        }
    }
    PRIO_MAKING.store(false, Ordering::SeqCst);
    ok
}

/// 让 AI 给待安排的排日子
async fn sugg_ai(app: &AppHandle, force: bool) -> bool {
    use std::sync::atomic::Ordering;
    let st = app.state::<AppState>();
    let (cfgs, max) = {
        let s = st.settings.lock().unwrap();
        (ai_cfgs(&s), s.overload_max)
    };
    if cfgs.is_empty() || SUGG_MAKING.swap(true, Ordering::SeqCst) {
        return false;
    }
    let t = now();
    let days = days_of(&st);
    let prep = {
        let db = st.db.lock().unwrap();
        if force || advise::sugg_ai_due(&db, t).unwrap_or(false) {
            advise::sugg_prompt(&db, t, max, &days).ok().filter(|p| !p.2.is_empty())
        } else {
            None
        }
    };
    let mut ok = false;
    if let Some((sys, user, rows)) = prep {
        let parsed = match ai::chat_any(&cfgs, &sys, &user, 0.3, 60).await {
            Ok(text) => advise::parse_sugg(&text, &rows, t),
            Err(e) => {
                eprintln!("排日子 AI 失败：{e}");
                None
            }
        };
        let got = parsed.is_some();
        let db = st.db.lock().unwrap();
        ok = advise::store_sugg(&db, parsed, &rows, t).is_ok() && got;
    }
    SUGG_MAKING.store(false, Ordering::SeqCst);
    ok
}

/// 让 AI 写这周的洞察
async fn week_ai(app: &AppHandle, force: bool) -> bool {
    use std::sync::atomic::Ordering;
    let st = app.state::<AppState>();
    let cfgs = ai_cfgs(&st.settings.lock().unwrap());
    if cfgs.is_empty() || WEEK_MAKING.swap(true, Ordering::SeqCst) {
        return false;
    }
    let t = now();
    let facts = {
        let db = st.db.lock().unwrap();
        if force || advise::load_week(&db, t).is_none() {
            advise::week_facts(&db, t).unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    let mut ok = false;
    if !facts.is_empty() {
        let (sys, user) = advise::week_prompt(&facts, t);
        let w = match ai::chat_any(&cfgs, &sys, &user, 0.5, 60).await {
            Ok(text) => advise::parse_week(&text).map(|lines| advise::WeekInsight { week: String::new(), lines, ai: true, at: timeparse::fmt_dt(t) }),
            Err(e) => {
                eprintln!("每周洞察 AI 失败：{e}");
                None
            }
        };
        let db = st.db.lock().unwrap();
        let w = w.unwrap_or(advise::WeekInsight { at: timeparse::fmt_dt(t), ..Default::default() });
        ok = w.ai;
        let _ = advise::save_week(&db, t, &advise::WeekInsight { week: plan::monday(t.date()).to_string(), ..w });
    }
    WEEK_MAKING.store(false, Ordering::SeqCst);
    ok
}

/// 定时检查时：有该重新判断的就在后台让 AI 做，做好了刷新界面
fn kick_advise(app: &AppHandle) {
    let st = app.state::<AppState>();
    if ai_cfgs(&st.settings.lock().unwrap()).is_empty() {
        return;
    }
    let t = now();
    let (p, g) = {
        let db = st.db.lock().unwrap();
        (advise::prio_ai_due(&db, t).unwrap_or(false), advise::sugg_ai_due(&db, t).unwrap_or(false))
    };
    if !p && !g {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let a = p && prio_ai(&app, false).await;
        let b = g && sugg_ai(&app, false).await;
        if a || b {
            emit_changed(&app);
        }
    });
}

/// 右键菜单里设优先级：high / mid / low；空的是交给 AI / 规则判断
#[tauri::command]
fn set_prio(app: AppHandle, st: State<AppState>, id: i64, level: String) -> R<()> {
    let level = if advise::LEVELS.contains(&level.as_str()) { level } else { String::new() };
    {
        let db = st.db.lock().unwrap();
        db.execute("UPDATE items SET prio = ?2 WHERE id = ?1", rusqlite::params![id, level]).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

/// 点「AI 重新判断」：马上让 AI 把所有待办的优先级判断一遍
#[tauri::command]
async fn prio_refresh(app: AppHandle) -> R<bool> {
    let ok = prio_ai(&app, true).await;
    emit_changed(&app);
    Ok(ok)
}

#[derive(Serialize)]
struct AdviseOut {
    overloads: Vec<advise::Overload>,
    sugg: Vec<advise::Sugg>,
    /// AI 正在排日子
    making: bool,
}

/// 「今天」「未来7天」上的超载提醒、「待安排」上的时间建议
#[tauri::command]
fn advise_get(st: State<AppState>) -> R<AdviseOut> {
    let t = now();
    let max = st.settings.lock().unwrap().overload_max;
    let days = days_of(&st);
    let db = st.db.lock().unwrap();
    Ok(AdviseOut {
        overloads: advise::overloads(&db, t, max, &days).map_err(es)?,
        sugg: advise::suggestions(&db, t, max, &days).map_err(es)?,
        making: SUGG_MAKING.load(std::sync::atomic::Ordering::SeqCst),
    })
}

/// 照建议把那天的挪走，返回挪了几件
fn overload_apply(st: &AppState, day: &str) -> R<usize> {
    let t = now();
    let max = st.settings.lock().unwrap().overload_max;
    let days = days_of(st);
    let db = st.db.lock().unwrap();
    let o = advise::overloads(&db, t, max, &days).map_err(es)?;
    let o = o.into_iter().find(|o| o.day == day).ok_or("那天已经不算太满了")?;
    for m in &o.moves {
        advise::move_to(&db, m.id, parse_dt(&m.to).ok_or("时间不对")?, t).map_err(es)?;
    }
    Ok(o.moves.len())
}

/// 超载提醒上的按钮：apply 照建议挪；ok 不用（这天件数没再变多就不再提醒）
#[tauri::command]
fn overload_act(app: AppHandle, st: State<AppState>, day: String, act: String) -> R<usize> {
    let n = match act.as_str() {
        "apply" => overload_apply(&st, &day)?,
        "ok" => {
            let t = now();
            let max = st.settings.lock().unwrap().overload_max;
            let days = days_of(&st);
            let db = st.db.lock().unwrap();
            let count = advise::overloads(&db, t, max, &days).map_err(es)?.into_iter().find(|o| o.day == day).map(|o| o.count).unwrap_or(0);
            assist::kv_set(&db, &format!("overload-ok:{day}"), &count.to_string()).map_err(es)?;
            0
        }
        _ => return Err("不认识的操作".into()),
    };
    emit_changed(&app);
    Ok(n)
}

/// 待安排的时间建议：accept 照建议排（ids 是要接受的）；no 不用（两周内不再建议这几条）
#[tauri::command]
fn sugg_act(app: AppHandle, st: State<AppState>, ids: Vec<i64>, act: String) -> R<usize> {
    let t = now();
    let max = st.settings.lock().unwrap().overload_max;
    let days = days_of(&st);
    let n = {
        let db = st.db.lock().unwrap();
        match act.as_str() {
            "accept" => {
                let list = advise::suggestions(&db, t, max, &days).map_err(es)?;
                let mut n = 0;
                for s in list.iter().filter(|s| ids.contains(&s.id)) {
                    let d = NaiveDate::parse_from_str(&s.date, "%Y-%m-%d").map_err(es)?;
                    let mut due = d.and_hms_opt(9, 0, 0).unwrap();
                    if due <= t {
                        due = timeparse::snooze_hour(t);
                    }
                    advise::move_to(&db, s.id, due, t).map_err(es)?;
                    n += 1;
                }
                n
            }
            "no" => {
                for id in &ids {
                    advise::dismiss(&db, &format!("sugg:{id}"), t + chrono::Duration::days(14)).map_err(es)?;
                }
                ids.len()
            }
            _ => return Err("不认识的操作".into()),
        }
    };
    emit_changed(&app);
    Ok(n)
}

/// 点「AI 重新排」
#[tauri::command]
async fn sugg_refresh(app: AppHandle) -> R<bool> {
    let ok = sugg_ai(&app, true).await;
    emit_changed(&app);
    Ok(ok)
}

#[derive(Serialize)]
struct WeekOut {
    /// 本地算出来的规律
    facts: Vec<advise::ILine>,
    /// AI 写的（空的是还没写）
    lines: Vec<String>,
    at: Option<String>,
    making: bool,
}

/// 「回顾」页上的本周洞察。有 AI、这周还没写过就在后台写，写好了刷新
#[tauri::command]
fn week_insight(app: AppHandle, st: State<AppState>) -> R<WeekOut> {
    let t = now();
    let has_ai = !ai_cfgs(&st.settings.lock().unwrap()).is_empty();
    let db = st.db.lock().unwrap();
    let facts = advise::week_facts(&db, t).map_err(es)?;
    let w = advise::load_week(&db, t);
    let making = has_ai && !facts.is_empty() && (w.is_none() || WEEK_MAKING.load(std::sync::atomic::Ordering::SeqCst));
    if has_ai && w.is_none() && !facts.is_empty() {
        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            if week_ai(&app2, false).await {
                let _ = app2.emit("week-insight", ());
            }
        });
    }
    let (lines, at) = match w.filter(|w| w.ai) {
        Some(w) => (w.lines, Some(w.at)),
        None => (Vec::new(), None),
    };
    Ok(WeekOut { facts, lines, at, making })
}

/// 点「AI 重新看看」
#[tauri::command]
async fn week_refresh(app: AppHandle) -> R<bool> {
    let ok = week_ai(&app, true).await;
    let _ = app.emit("week-insight", ());
    Ok(ok)
}

// ---------- 全局搜索 ----------

#[tauri::command]
fn search_all(st: State<AppState>, q: String) -> R<search::Results> {
    let db = st.db.lock().unwrap();
    search::search(&db, &q).map_err(es)
}

// ---------- 今日聚焦 ----------

#[derive(Serialize)]
struct FocusOut {
    focus: insight::Focus,
    /// 聚焦的这件已经做完了
    done: bool,
    /// AI 正在挑，等一下会刷新
    making: bool,
    /// 0.24：接下来最该做的（和聚焦的那件凑成「今天最重要的 3 件事」）
    more: Vec<insight::Cand>,
}

static FOCUS_MAKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 按本地规则挑一件（排除今天换过、做完过的）
fn focus_local(db: &Connection, facts: &assist::Facts, t: NaiveDateTime, prev: Option<&insight::Focus>) -> R<insight::Focus> {
    let ex = prev.map(|p| p.exclude()).unwrap_or_default();
    let cands = insight::candidates(db, facts, t, &ex).map_err(es)?;
    Ok(match cands.first() {
        Some(c) => insight::Focus::from_cand(c, t, prev),
        None => insight::Focus::empty(t, prev),
    })
}

/// 让 AI 在候选里挑一件、写理由，挑好了存起来（期间用户又换过就不存）。返回有没有存。
async fn focus_ai(app: &AppHandle, base: insight::Focus) -> bool {
    use std::sync::atomic::Ordering;
    if base.key.is_empty() || FOCUS_MAKING.swap(true, Ordering::SeqCst) {
        return false;
    }
    let st = app.state::<AppState>();
    let t = now();
    let s = st.settings.lock().unwrap().clone();
    let cfgs = ai_cfgs(&s);
    let prep = {
        let db = st.db.lock().unwrap();
        assist::facts(&db, t, s.stale_days)
            .and_then(|f| insight::candidates(&db, &f, t, &base.exclude()).map(|c| (f, c)))
    };
    let mut saved = false;
    if let (Ok((facts, cands)), false) = (prep, cfgs.is_empty()) {
        if !cands.is_empty() {
            let (sys, user) = insight::focus_prompt(&cands, &facts, t);
            match ai::chat_any(&cfgs, &sys, &user, 0.3, 30).await {
                Ok(text) => {
                    if let Some((k, why)) = insight::parse_pick(&text, cands.len()) {
                        let mut f = insight::Focus::from_cand(&cands[k], t, Some(&base));
                        if !why.is_empty() {
                            f.why = why;
                        }
                        f.ai = true;
                        let db = st.db.lock().unwrap();
                        let cur = insight::load(&db, t.date());
                        if cur.map(|c| c.at == base.at && c.key == base.key).unwrap_or(true) {
                            saved = insight::save(&db, t.date(), &f).is_ok();
                        }
                    }
                }
                Err(e) => eprintln!("今日聚焦 AI 失败：{e}"),
            }
        }
    }
    FOCUS_MAKING.store(false, Ordering::SeqCst);
    saved
}

fn focus_out(db: &Connection, f: insight::Focus, facts: &assist::Facts, making: bool) -> R<FocusOut> {
    let done = insight::state(db, &f, facts).map_err(es)? == insight::State::Done;
    // 聚焦的那件以外，再挑两件待办（聚焦的做完了或者没有，就挑三件）
    let mut ex = f.exclude();
    if !f.key.is_empty() {
        ex.push(f.key.clone());
    }
    let n = if f.key.is_empty() || done { 3 } else { 2 };
    let more = insight::candidates(db, facts, now(), &ex)
        .map_err(es)?
        .into_iter()
        .filter(|c| c.item_id.is_some())
        .take(n)
        .collect();
    Ok(FocusOut { focus: f, done, making, more })
}

/// 今天还没挑今日聚焦的话挑一件（9:00 的简报里会带上）
async fn ensure_focus(app: &AppHandle) {
    let st = app.state::<AppState>();
    let t = now();
    let stale = st.settings.lock().unwrap().stale_days;
    let base = {
        let db = st.db.lock().unwrap();
        let Ok(facts) = assist::facts(&db, t, stale) else { return };
        let stored = insight::load(&db, t.date());
        if let Some(f) = &stored {
            if insight::state(&db, f, &facts).map(|s| s != insight::State::Gone).unwrap_or(true) {
                return;
            }
        }
        let Ok(f) = focus_local(&db, &facts, t, stored.as_ref()) else { return };
        let _ = insight::save(&db, t.date(), &f);
        f
    };
    if focus_ai(app, base).await {
        let _ = app.emit("focus-changed", ());
    }
}

/// 「今天」页上的今日聚焦。今天还没挑过（或者那件删了）就先按本地规则挑一件，有 AI 的话在后台让 AI 重新挑。
#[tauri::command]
fn focus_get(app: AppHandle, st: State<AppState>) -> R<FocusOut> {
    let t = now();
    let (stale, has_ai) = {
        let s = st.settings.lock().unwrap();
        (s.stale_days, !ai_cfgs(&s).is_empty())
    };
    let db = st.db.lock().unwrap();
    let facts = assist::facts(&db, t, stale).map_err(es)?;
    let stored = insight::load(&db, t.date());
    if let Some(f) = &stored {
        if insight::state(&db, f, &facts).map_err(es)? != insight::State::Gone {
            let making = !f.ai && has_ai && FOCUS_MAKING.load(std::sync::atomic::Ordering::SeqCst);
            return focus_out(&db, f.clone(), &facts, making);
        }
    }
    let f = focus_local(&db, &facts, t, stored.as_ref())?;
    insight::save(&db, t.date(), &f).map_err(es)?;
    let making = has_ai && !f.key.is_empty();
    if making {
        let (app2, base) = (app.clone(), f.clone());
        tauri::async_runtime::spawn(async move {
            if focus_ai(&app2, base).await {
                let _ = app2.emit("focus-changed", ());
            }
        });
    }
    focus_out(&db, f, &facts, making)
}

/// 今日聚焦上的按钮：skip 换一件；next 做完了再挑一件；reset 换过的都放回来重新挑；follow 客户没动静的，记一条今天跟进
#[tauri::command]
async fn focus_act(app: AppHandle, act: String) -> R<FocusOut> {
    let st = app.state::<AppState>();
    let t = now();
    let s = st.settings.lock().unwrap().clone();
    let has_ai = !ai_cfgs(&s).is_empty();
    let base = {
        let db = st.db.lock().unwrap();
        let facts = assist::facts(&db, t, s.stale_days).map_err(es)?;
        let mut prev = insight::load(&db, t.date()).unwrap_or_else(|| insight::Focus::empty(t, None));
        match act.as_str() {
            "follow" => {
                if prev.code.is_empty() {
                    return Err("这一件不是客户跟进".into());
                }
                let id = follow_code(&db, &s.categories, &prev.code, t)?;
                prev.key = format!("item:{id}");
                prev.item_id = Some(id);
                prev.at = timeparse::fmt_dt(t);
                insight::save(&db, t.date(), &prev).map_err(es)?;
                drop(db);
                emit_changed(&app);
                let db = st.db.lock().unwrap();
                let facts = assist::facts(&db, t, s.stale_days).map_err(es)?;
                return focus_out(&db, prev, &facts, false);
            }
            "skip" if !prev.key.is_empty() => prev.skipped.push(prev.key.clone()),
            "next" if !prev.key.is_empty() => prev.finished.push(prev.key.clone()),
            "reset" => prev.skipped.clear(),
            _ => {}
        }
        let f = focus_local(&db, &facts, t, Some(&prev))?;
        insight::save(&db, t.date(), &f).map_err(es)?;
        f
    };
    if has_ai {
        focus_ai(&app, base).await;
    }
    let db = st.db.lock().unwrap();
    let facts = assist::facts(&db, t, s.stale_days).map_err(es)?;
    let f = insight::load(&db, t.date()).unwrap_or_else(|| insight::Focus::empty(t, None));
    focus_out(&db, f, &facts, false)
}

// ---------- 周期回顾 ----------

#[derive(Serialize)]
struct ReviewOut {
    #[serde(flatten)]
    review: insight::Review,
    text: String,
    ai: bool,
    at: Option<String>,
    /// AI 写完以后数据又变了
    outdated: bool,
}

fn review_out(db: &Connection, key: &str) -> R<ReviewOut> {
    let t = now();
    let p = insight::period(key)
        .or_else(|| insight::period(&format!("week:{}", t.date())))
        .ok_or("不认识的周期")?;
    let r = insight::review(db, &p, t).map_err(es)?;
    let saved = insight::load_summary(db, &p.key);
    Ok(match saved {
        Some(s) => ReviewOut { outdated: s.sig != r.signature(), text: s.text, ai: true, at: Some(s.at), review: r },
        None => ReviewOut { text: insight::local_summary(&r), ai: false, at: None, outdated: false, review: r },
    })
}

/// 回顾页上一周 / 一个月的回顾。period：week:YYYY-MM-DD / month:YYYY-MM
#[tauri::command]
fn period_review(st: State<AppState>, period: String) -> R<ReviewOut> {
    let db = st.db.lock().unwrap();
    review_out(&db, &period)
}

/// 让 AI 写这一周 / 这个月的总结
#[tauri::command]
async fn review_summarize(app: AppHandle, period: String) -> R<ReviewOut> {
    let st = app.state::<AppState>();
    let cfgs = ai_cfgs(&st.settings.lock().unwrap());
    if cfgs.is_empty() {
        return Err("还没设置 AI：在设置里填好 AI 的 Key 就能让 AI 写总结".into());
    }
    let p = insight::period(&period).ok_or("不认识的周期")?;
    let r = {
        let db = st.db.lock().unwrap();
        insight::review(&db, &p, now()).map_err(es)?
    };
    let (sys, user) = insight::review_prompt(&r);
    let text = ai::chat_any(&cfgs, &sys, &user, 0.5, 60).await?;
    let text = insight::clean_summary(&text).ok_or("AI 没写出内容，再试一次")?;
    let db = st.db.lock().unwrap();
    insight::save_summary(&db, &p.key, &insight::Summary { text, at: timeparse::fmt_dt(now()), sig: r.signature() }).map_err(es)?;
    review_out(&db, &p.key)
}

// ---------- AI 起草周计划 ----------

#[derive(Serialize)]
struct DraftOut {
    lines: Vec<assist::Suggestion>,
    ai: bool,
    note: String,
}

/// 起草某一周的计划（不给就是本周）：有 AI 用 AI，没有或调不通就按本地规则挑
#[tauri::command]
async fn plan_draft(app: AppHandle, week: Option<String>) -> R<DraftOut> {
    let st = app.state::<AppState>();
    let t = now();
    let w = match week {
        Some(w) => plan_week_arg(&w)?,
        None => plan::week_key(t.date()),
    };
    let s = st.settings.lock().unwrap().clone();
    let (local, prompt, existing) = {
        let db = st.db.lock().unwrap();
        let local = assist::draft_local(&db, &w, &s.plan_sections, t, s.stale_days).map_err(es)?;
        let prompt = assist::draft_prompt(&db, &w, &s.plan_sections, t, s.stale_days).map_err(es)?;
        let existing: Vec<String> = plan::week(&db, &w, &s.plan_sections, t).map_err(es)?.lines.into_iter().map(|l| l.text).collect();
        (local, prompt, existing)
    };
    let cfgs = ai_cfgs(&s);
    let fallback = |why: &str| DraftOut {
        note: if local.is_empty() {
            format!("{why}，也没找到这周要做的待办。")
        } else {
            format!("{why}，先按这周要做的待办列了一份。")
        },
        lines: local.clone(),
        ai: false,
    };
    if cfgs.is_empty() {
        return Ok(fallback("还没设置 AI"));
    }
    match ai::chat_any(&cfgs, &prompt.0, &prompt.1, 0.3, 60).await {
        Ok(text) => match assist::parse_draft(&text, &s.plan_sections, &existing) {
            Some(lines) => Ok(DraftOut {
                note: if lines.is_empty() { "AI 觉得这周没有要新加的。".into() } else { String::new() },
                lines,
                ai: true,
            }),
            None => Ok(fallback("AI 没有按格式回复")),
        },
        Err(e) => {
            eprintln!("起草周计划 AI 失败：{e}");
            Ok(fallback("AI 没连上"))
        }
    }
}

// ---------- 一句话改待办、随口问 ----------

/// 这句话是新记一条（new）、要改已有的（edit）、还是在问（ask）。只用本地规则，很快。
#[tauri::command]
fn input_intent(raw: String) -> ask::Intent {
    ask::intent(&raw)
}

/// 读出最近的待办和要用的 AI（先读设置再锁数据库）
fn ask_data(app: &AppHandle, t: NaiveDateTime) -> R<(Vec<db::Item>, Vec<ask::PlanHit>, Vec<settings::ProviderCfg>)> {
    let st = app.state::<AppState>();
    let cfgs = ai_cfgs(&st.settings.lock().unwrap());
    let db = st.db.lock().unwrap();
    let items = db::recent(&db, t - chrono::Duration::days(180)).map_err(es)?;
    let lines = ask::load_lines(&db, t).map_err(es)?;
    Ok((items, lines, cfgs))
}

/// 一句话改待办：找出要改哪几条、怎么改，交给用户确认（这里不改数据）
#[tauri::command]
async fn edit_propose(app: AppHandle, raw: String) -> R<ask::EditOut> {
    let t = now();
    let (items, _, cfgs) = ask_data(&app, t)?;
    let local = ask::edit_local(&items, &raw, t);
    if cfgs.is_empty() {
        return Ok(local);
    }
    let (system, user, shown) = ask::edit_prompt(&items, &raw, t);
    match ai::chat_any(&cfgs, &system, &user, 0.1, 40).await {
        Ok(c) => match ask::parse_edit(&c, &items, &shown) {
            Some(o) if !o.changes.is_empty() => Ok(o),
            // AI 没找到、本地也没找到：用 AI 的说明
            Some(o) if local.changes.is_empty() && !o.note.is_empty() => Ok(ask::EditOut { note: o.note, ..local }),
            _ => Ok(local),
        },
        Err(e) => {
            eprintln!("一句话改待办 AI 失败：{e}");
            Ok(local)
        }
    }
}

/// 用户确认后执行改动，返回改了的 id
#[tauri::command]
fn edit_apply(app: AppHandle, st: State<AppState>, changes: Vec<ask::Apply>) -> R<Option<u64>> {
    let t = now();
    let mut dels = Vec::new();
    let mut token = None;
    {
        let db = st.db.lock().unwrap();
        for c in &changes {
            let Some(it) = db::get(&db, c.id).map_err(es)? else { continue };
            match c.action.as_str() {
                "due" | "someday" => {
                    let kind = if c.action == "someday" { Kind::None } else { Kind::parse(c.kind.as_deref().unwrap_or("remind")) };
                    let due = c.due_at.as_deref().and_then(parse_dt);
                    if kind != Kind::None && due.is_none() {
                        continue;
                    }
                    let plan = timeparse::plan_for(kind, due, t);
                    db::user_update(&db, c.id, &it.title, &it.category, &plan, t).map_err(es)?;
                    if kind == Kind::None {
                        db::set_repeat(&db, c.id, "").map_err(es)?;
                    }
                }
                "rename" => {
                    let title = c.title.as_deref().unwrap_or("").trim();
                    if title.is_empty() {
                        continue;
                    }
                    db::set_title(&db, c.id, title, t).map_err(es)?;
                }
                "done" => {
                    db::complete(&db, c.id, t).map_err(es)?;
                    plan::on_item_done(&db, c.id, t).map_err(es)?;
                }
                "delete" => {
                    dels.push(c.id);
                }
                _ => continue,
            }
        }
        // 和列表上的删除一样能撤销
        if !dels.is_empty() {
            token = Some(trash::delete(&db, &st.data_dir, &dels).map_err(es)?);
        }
    }
    emit_changed(&app);
    Ok(token)
}

/// 随口问：本地找出相关的记录，有 AI 时让 AI 用一两句话回答
#[tauri::command]
async fn ask_question(app: AppHandle, raw: String) -> R<ask::AskOut> {
    let t = now();
    let (items, lines, cfgs) = ask_data(&app, t)?;
    let local = ask::ask_local(&items, &lines, &raw, t);
    if cfgs.is_empty() {
        return Ok(local);
    }
    let (system, user) = ask::ask_prompt(&items, &local, &raw, t);
    match ai::chat_any(&cfgs, &system, &user, 0.3, 40).await {
        Ok(c) => Ok(match ask::clean_answer(&c) {
            Some(a) => ask::AskOut { answer: a, ai: true, ..local },
            None => local,
        }),
        Err(e) => {
            eprintln!("随口问 AI 失败：{e}");
            Ok(local)
        }
    }
}

/// 快捷键输入框按内容调整高度（显示确认面板、回答时变高）
#[tauri::command]
fn fit_capture(app: AppHandle, height: f64) -> R<()> {
    let w = app.get_webview_window("capture").ok_or("找不到记录窗口")?;
    size_capture(&w, height.clamp(96.0, 620.0))
}

fn size_capture(w: &tauri::WebviewWindow, h: f64) -> R<()> {
    // 字号调大了，窗口跟着按比例放大
    let z = zoom(w.app_handle());
    let h = h * z;
    if (w.inner_size().map(|s| s.height as f64 / w.scale_factor().unwrap_or(1.0)).unwrap_or(0.0) - h).abs() < 1.0 {
        return Ok(());
    }
    // Linux 上不能调整大小的窗口改不了尺寸，临时放开
    let _ = w.set_resizable(true);
    let r = w.set_size(LogicalSize::new(620.0 * z, h)).map_err(es);
    let _ = w.set_resizable(false);
    r
}

// ---------- 语音记一条 ----------

/// 语音转文字用哪家（显示在界面上）；没有能用的就是 None
#[tauri::command]
fn voice_ready(st: State<AppState>) -> Option<String> {
    let s = st.settings.lock().unwrap();
    voice::targets(&s).first().map(|(k, _)| voice::name(k).to_string())
}

/// audio：16kHz 单声道 WAV 的 base64。转好的文字填回输入框，由用户看过再回车。
#[tauri::command]
async fn transcribe(app: AppHandle, audio: String) -> R<String> {
    let (targets, codes) = {
        let st = app.state::<AppState>();
        let targets = voice::targets(&st.settings.lock().unwrap());
        let db = st.db.lock().unwrap();
        let items = db::recent(&db, now() - chrono::Duration::days(60)).unwrap_or_default();
        // 最近常用的代号，帮语音模型认准字母
        let mut count: Vec<(String, usize)> = Vec::new();
        for it in &items {
            for c in assist::codes_of(&it.title) {
                match count.iter_mut().find(|(k, _)| *k == c) {
                    Some(e) => e.1 += 1,
                    None => count.push((c, 1)),
                }
            }
        }
        count.sort_by(|a, b| b.1.cmp(&a.1));
        (targets, count.into_iter().take(12).map(|c| c.0).collect::<Vec<_>>())
    };
    voice::transcribe(&targets, &audio, &voice::hint(&codes)).await
}

/// 自测、演示时没有麦克风：界面用一段假的声音代替
#[tauri::command]
fn fake_mic() -> bool {
    std::env::var("QUICKNOTE_FAKE_MIC").is_ok() || selftest_path().is_some()
}

// ---------- 给前端调用的命令 ----------

/// on_date：在日历上选中某天时记的，原话没说日期就记在那天（YYYY-MM-DD）。
/// category：在某个分类下记的，直接归到这个分类，AI 整理时不再改。
#[tauri::command]
async fn add_item(app: AppHandle, raw: String, on_date: Option<String>, category: Option<String>) -> R<db::Item> {
    let mut raw = raw.trim().to_string();
    if raw.is_empty() {
        return Err("内容是空的".into());
    }
    let t = now();
    if let Some(d) = on_date.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
        if timeparse::parse(&raw, t).date.is_none() {
            // 带上年份：不带的话，翻到去年、后年的日历上记，会被当成最近的那个几月几日
            raw = format!("{}年{}月{}日 {raw}", d.year(), d.month(), d.day());
        }
    }
    let (no_time_today, category) = {
        let s = app.state::<AppState>().settings.lock().unwrap().clone();
        let c = category.map(|c| c.trim().to_string()).filter(|c| s.categories.contains(c));
        // 原话里直接说了分类名（「待发货」）的，归到那个分类
        let c = c.or_else(|| timeparse::category_of(&raw, &s.categories));
        (s.no_time_today, c)
    };
    let parsed = timeparse::parse(&raw, t);
    let plan = timeparse::plan_with(&parsed, t, no_time_today);
    // 标题去掉「本周五中午提醒我」「比较重要」这些话，AI 整理好以后再换成 AI 的
    let title: String = timeparse::clean_title(&raw, t).chars().take(60).collect();
    let prio = timeparse::prio_of(&raw);
    let item = {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        let id = db::insert(&db, &raw, &title, &plan, t).map_err(es)?;
        if let Some(c) = &category {
            db::set_category(&db, id, c).map_err(es)?;
        }
        if let Some(p) = prio {
            db.execute("UPDATE items SET prio = ?2 WHERE id = ?1", rusqlite::params![id, p]).map_err(es)?;
        }
        if let Some(r) = &parsed.repeat {
            db::set_repeat(&db, id, r).map_err(es)?;
        }
        db::get(&db, id).map_err(es)?.ok_or("保存失败")?
    };
    emit_changed(&app);
    spawn_ai(&app, item.id);
    Ok(item)
}

// ---------- 0.24.0：AI 收件箱 ----------

#[derive(Serialize)]
struct InboxOut {
    items: Vec<inbox::Draft>,
    /// 是 AI 拆的
    ai: bool,
    /// 没用上 AI 的原因（没设置、调不通）
    note: String,
}

/// 一大段话、邮件、聊天记录拆成一条条待办（还没保存，前端确认后再存）
#[tauri::command]
async fn inbox_split(app: AppHandle, text: String) -> R<InboxOut> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("内容是空的".into());
    }
    let t = now();
    let s = app.state::<AppState>().settings.lock().unwrap().clone();
    let cfgs = ai_cfgs(&s);
    let local = || inbox::split_local(&text, t, &s.categories, s.no_time_today);
    if cfgs.is_empty() {
        return Ok(InboxOut { items: local(), ai: false, note: "还没设置 AI，先按句子拆的".into() });
    }
    let (sys, user) = inbox::prompt(&text, t, &s.categories);
    match ai::chat_any(&cfgs, &sys, &user, 0.2, 60).await {
        Ok(reply) => match inbox::parse_ai(&reply, &text, t, &s.categories) {
            Some(items) => Ok(InboxOut { items, ai: true, note: String::new() }),
            None => Ok(InboxOut { items: local(), ai: false, note: "AI 没按格式回复，先按句子拆的".into() }),
        },
        Err(e) => {
            eprintln!("AI 收件箱失败：{e}");
            Ok(InboxOut { items: local(), ai: false, note: "AI 没调通，先按句子拆的".into() })
        }
    }
}

/// 输入框里粘了一大段：像不像好几件事
#[tauri::command]
fn inbox_looks_multi(text: String) -> bool {
    inbox::looks_multi(&text)
}

/// 确认好的几条一次保存
#[tauri::command]
fn inbox_save(app: AppHandle, st: State<AppState>, items: Vec<inbox::Save>) -> R<Vec<i64>> {
    let cats = st.settings.lock().unwrap().categories.clone();
    let ids = {
        let db = st.db.lock().unwrap();
        inbox::save(&db, &items, &cats, now()).map_err(es)?
    };
    emit_changed(&app);
    Ok(ids)
}

/// 从快捷键记录框里点「拆成多条」：打开主窗口的收件箱，带上这段话
#[tauri::command]
fn open_inbox(app: AppHandle, text: String) {
    show_main(&app);
    let _ = app.emit_to("main", "open-inbox", text);
}

// ---------- 0.24.0：日报、周报 ----------

#[derive(Serialize)]
struct ReportOut {
    #[serde(flatten)]
    report: report::Report,
    /// AI 改写过的（没有就是空的）
    ai_text: String,
    ai_at: Option<String>,
    /// AI 写完以后记录又变了
    outdated: bool,
}

fn report_out(st: &AppState, kind: &str, date: Option<String>) -> R<ReportOut> {
    let t = now();
    let d = date.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or(t.date());
    let d = d.min(t.date());
    let k = report::Kind::parse(kind);
    let cats = st.settings.lock().unwrap().categories.clone();
    let db = st.db.lock().unwrap();
    let r = report::build(&db, k, d, &cats, t).map_err(es)?;
    let ai = report::load_ai(&db, k, &r.date);
    let outdated = ai.as_ref().map(|a| a.base != r.text).unwrap_or(false);
    Ok(ReportOut {
        ai_text: ai.as_ref().map(|a| a.text.clone()).unwrap_or_default(),
        ai_at: ai.map(|a| a.at),
        outdated,
        report: r,
    })
}

/// kind：day / week；date：哪一天（YYYY-MM-DD，不填是今天）
#[tauri::command]
fn report_get(st: State<AppState>, kind: String, date: Option<String>) -> R<ReportOut> {
    report_out(&st, &kind, date)
}

/// 让 AI 改写得更通顺，存起来（切走再回来还在）
#[tauri::command]
async fn report_ai(app: AppHandle, kind: String, date: Option<String>) -> R<ReportOut> {
    let st = app.state::<AppState>();
    let base = report_out(&st, &kind, date.clone())?;
    if base.report.empty {
        return Err("这段时间还没有记录，没什么可写的".into());
    }
    let cfgs = ai_cfgs(&st.settings.lock().unwrap());
    if cfgs.is_empty() {
        return Err("还没设置 AI".into());
    }
    let k = report::Kind::parse(&kind);
    let (sys, user) = report::prompt(k, &base.report.text);
    let reply = ai::chat_any(&cfgs, &sys, &user, 0.3, 60).await?;
    let text = report::clean_ai(&reply).ok_or("AI 没写出内容，再试一次")?;
    {
        let db = st.db.lock().unwrap();
        let a = report::AiText { text, at: timeparse::fmt_dt(now()), base: base.report.text.clone() };
        report::save_ai(&db, k, &base.report.date, &a).map_err(es)?;
    }
    report_out(&st, &kind, Some(base.report.date))
}

#[tauri::command]
fn list_items(st: State<AppState>, view: String, category: Option<String>, query: Option<String>) -> R<Vec<db::Item>> {
    let db = st.db.lock().unwrap();
    db::list(&db, &view, category.as_deref(), query.as_deref(), now()).map_err(es)
}

/// 日历上的法定节假日、调休上班日（JSON 文本）
#[tauri::command]
fn holidays(st: State<AppState>) -> String {
    holidays::load(&st.data_dir)
}

/// 本周计划的历史：有内容的每一周，完成了几行、一共几行，新的在前
#[tauri::command]
fn plan_history(st: State<AppState>) -> R<Vec<plan::WeekSum>> {
    let db = st.db.lock().unwrap();
    plan::history(&db).map_err(es)
}

#[tauri::command]
fn counts(st: State<AppState>) -> R<db::Counts> {
    let sync = plan_sync_args(&st);
    let db = st.db.lock().unwrap();
    let t = now();
    if let Some((secs, cats)) = sync {
        let _ = plan::sync(&db, &secs, &cats, t);
    }
    db::counts(&db, t).map_err(es)
}

/// 「回顾」页和左边栏热力图的统计。start：热力图从哪天开始（YYYY-MM-DD）。
#[tauri::command]
fn stats(st: State<AppState>, start: String) -> R<db::Stats> {
    let start = NaiveDate::parse_from_str(&start, "%Y-%m-%d").map_err(es)?;
    let db = st.db.lock().unwrap();
    db::stats(&db, start, now()).map_err(es)
}

/// 输入时预览：这句话会被排到什么时候（本地规则，AI 整理后可能再调整）。
#[derive(Serialize)]
struct Preview {
    kind: Kind,
    due_at: Option<String>,
    /// 重复的说法，比如「每月 5 号」
    repeat: Option<String>,
    /// 0.23.0：本地识别出的标题、优先级、分类（AI 整理后可能再调整）
    title: String,
    prio: Option<&'static str>,
    category: Option<String>,
}

#[tauri::command]
fn preview_item(st: State<AppState>, raw: String, on_date: Option<String>) -> Preview {
    let t = now();
    let mut raw = raw.trim().to_string();
    if let Some(d) = on_date.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
        if timeparse::parse(&raw, t).date.is_none() {
            // 带上年份：不带的话，翻到去年、后年的日历上记，会被当成最近的那个几月几日
            raw = format!("{}年{}月{}日 {raw}", d.year(), d.month(), d.day());
        }
    }
    let (no_time_today, cats) = {
        let s = st.settings.lock().unwrap();
        (s.no_time_today, s.categories.clone())
    };
    let parsed = timeparse::parse(&raw, t);
    let plan = timeparse::plan_with(&parsed, t, no_time_today);
    let repeat = parsed.repeat.as_deref().and_then(repeat::Rule::parse).map(|r| r.label());
    Preview {
        kind: plan.kind,
        due_at: plan.due_at.map(timeparse::fmt_dt),
        repeat,
        title: timeparse::clean_title(&raw, t).chars().take(60).collect(),
        prio: timeparse::prio_of(&raw),
        category: timeparse::category_of(&raw, &cats),
    }
}

/// 点标题直接改标题。
#[tauri::command]
fn rename_item(app: AppHandle, st: State<AppState>, id: i64, title: String) -> R<()> {
    let title = title.trim();
    if title.is_empty() {
        return Err("标题不能是空的".into());
    }
    {
        let db = st.db.lock().unwrap();
        db::set_title(&db, id, title, now()).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

// ---------- 分类 ----------

fn save_categories(app: &AppHandle, f: impl FnOnce(&mut Vec<String>) -> R<()>) -> R<Vec<String>> {
    let st = app.state::<AppState>();
    let mut s = st.settings.lock().unwrap();
    let mut cats = s.categories.clone();
    f(&mut cats)?;
    s.categories = cats.clone();
    settings::save(&st.settings_path, &s)?;
    Ok(cats)
}

fn clean_cat(name: &str) -> R<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("分类名不能是空的".into());
    }
    if n.chars().count() > 12 {
        return Err("分类名最多 12 个字".into());
    }
    Ok(n.to_string())
}

#[tauri::command]
fn add_category(app: AppHandle, name: String) -> R<Vec<String>> {
    let name = clean_cat(&name)?;
    let cats = save_categories(&app, |c| {
        if c.contains(&name) {
            return Err(format!("已经有「{name}」这个分类了"));
        }
        c.push(name.clone());
        Ok(())
    })?;
    emit_changed(&app);
    Ok(cats)
}

#[tauri::command]
fn rename_category(app: AppHandle, old: String, new: String) -> R<Vec<String>> {
    let new = clean_cat(&new)?;
    let cats = save_categories(&app, |c| {
        if old == new {
            return Ok(());
        }
        if c.contains(&new) {
            return Err(format!("已经有「{new}」这个分类了"));
        }
        let i = c.iter().position(|x| *x == old).ok_or("找不到这个分类")?;
        c[i] = new.clone();
        Ok(())
    })?;
    {
        // 自己挑的颜色跟着新名字走
        let st = app.state::<AppState>();
        let mut s = st.settings.lock().unwrap();
        if let Some(c) = s.cat_colors.remove(&old) {
            s.cat_colors.insert(new.clone(), c);
            settings::save(&st.settings_path, &s)?;
        }
    }
    {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        db::rename_category(&db, &old, &new).map_err(es)?;
    }
    emit_changed(&app);
    Ok(cats)
}

#[tauri::command]
fn delete_category(app: AppHandle, name: String) -> R<Vec<String>> {
    let cats = save_categories(&app, |c| {
        c.retain(|x| *x != name);
        Ok(())
    })?;
    {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        db::clear_category(&db, &name).map_err(es)?;
    }
    emit_changed(&app);
    Ok(cats)
}

/// 调整分类顺序：delta = -1 上移，1 下移。
#[tauri::command]
fn move_category(app: AppHandle, name: String, delta: i32) -> R<Vec<String>> {
    let cats = save_categories(&app, |c| {
        let i = c.iter().position(|x| *x == name).ok_or("找不到这个分类")?;
        let j = i as i32 + delta;
        if j >= 0 && (j as usize) < c.len() {
            c.swap(i, j as usize);
        }
        Ok(())
    })?;
    emit_changed(&app);
    Ok(cats)
}

// ---------- 周计划 ----------

/// 自动同步打开时：周计划的栏目、分类
fn plan_sync_args(st: &AppState) -> Option<(Vec<String>, Vec<String>)> {
    let s = st.settings.lock().unwrap();
    s.plan_sync.then(|| (s.plan_sections.clone(), s.categories.clone()))
}

fn plan_week_arg(week: &str) -> R<String> {
    plan::parse_week(week).ok_or_else(|| "日期不对".to_string())
}

/// 某一周的计划；week 不给就是本周。打开本周时，上周没做完的会先带过来，周一的提醒也就不用再弹了。
#[tauri::command]
fn plan_week(app: AppHandle, st: State<AppState>, week: Option<String>) -> R<plan::Week> {
    let t = now();
    let cur = plan::week_key(t.date());
    let w = match week {
        Some(w) => plan_week_arg(&w)?,
        None => cur.clone(),
    };
    let secs = st.settings.lock().unwrap().plan_sections.clone();
    let sync = plan_sync_args(&st);
    let (wk, was_alerting) = {
        let db = st.db.lock().unwrap();
        let mut was = false;
        if w == cur {
            plan::ensure_carry(&db, t).map_err(es)?;
            if let Some((secs, cats)) = &sync {
                plan::sync(&db, secs, cats, t).map_err(es)?;
            }
            was = !plan::alerting(&db, t).map_err(es)?.is_empty();
            plan::seen(&db, t).map_err(es)?;
        }
        (plan::week(&db, &w, &secs, t).map_err(es)?, was)
    };
    if was_alerting {
        // 让提醒弹窗收起周计划的提醒
        emit_changed(&app);
    }
    Ok(wk)
}

/// 加几行（粘贴多行时一次加好几行）。after：插在哪一行后面，不给就加在最后。
#[tauri::command]
fn plan_add(app: AppHandle, st: State<AppState>, week: String, section: String, texts: Vec<String>, after: Option<i64>) -> R<Vec<i64>> {
    let w = plan_week_arg(&week)?;
    let ids = {
        let db = st.db.lock().unwrap();
        plan::add(&db, &w, section.trim(), &texts, after, now()).map_err(es)?
    };
    emit_changed(&app);
    Ok(ids)
}

/// 拖动周计划的一行：放到 section 栏 before 这一行前面
#[tauri::command]
fn plan_move(app: AppHandle, st: State<AppState>, id: i64, section: String, before: Option<i64>) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        plan::move_line(&db, id, section.trim(), before).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn plan_edit(app: AppHandle, st: State<AppState>, id: i64, text: String) -> R<()> {
    if text.trim().is_empty() {
        return Err("内容不能是空的".into());
    }
    {
        let db = st.db.lock().unwrap();
        plan::edit(&db, id, &text).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn plan_toggle(app: AppHandle, st: State<AppState>, id: i64, done: bool) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        plan::set_done(&db, id, done, now()).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn plan_delete(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        plan::delete(&db, id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn plan_restore(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        plan::restore(&db, id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

/// 给计划里的一行设提醒（会变成一条待办，到点弹出来）。
#[tauri::command]
fn plan_set_remind(app: AppHandle, st: State<AppState>, id: i64, due_at: String) -> R<()> {
    let due = parse_dt(&due_at).ok_or("时间不对")?;
    {
        let db = st.db.lock().unwrap();
        plan::set_remind(&db, id, due, now()).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
fn plan_clear_remind(app: AppHandle, st: State<AppState>, id: i64) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        plan::clear_remind(&db, id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

/// 正在提醒的「定本周计划」「回顾这一周」
#[tauri::command]
fn plan_prompts(st: State<AppState>) -> R<Vec<plan::Prompt>> {
    let db = st.db.lock().unwrap();
    plan::alerting(&db, now()).map_err(es)
}

/// act：open 打开周计划；hour 一小时后再提醒；ok 知道了
#[tauri::command]
fn plan_prompt_act(app: AppHandle, st: State<AppState>, kind: String, act: String) -> R<()> {
    {
        let db = st.db.lock().unwrap();
        plan::prompt_act(&db, &kind, &act, now()).map_err(es)?;
    }
    if act == "open" {
        show_main(&app);
        let _ = app.emit("open-view", "plan");
    }
    emit_changed(&app);
    Ok(())
}

fn save_plan_sections(app: &AppHandle, f: impl FnOnce(&mut Vec<String>) -> R<()>) -> R<Vec<String>> {
    let st = app.state::<AppState>();
    let mut s = st.settings.lock().unwrap();
    let mut secs = s.plan_sections.clone();
    f(&mut secs)?;
    s.plan_sections = secs.clone();
    settings::save(&st.settings_path, &s)?;
    Ok(secs)
}

fn clean_section(name: &str) -> R<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("栏目名不能是空的".into());
    }
    if n.chars().count() > 16 {
        return Err("栏目名最多 16 个字".into());
    }
    Ok(n.to_string())
}

#[tauri::command]
fn plan_section_add(app: AppHandle, name: String) -> R<Vec<String>> {
    let name = clean_section(&name)?;
    let secs = save_plan_sections(&app, |c| {
        if c.contains(&name) {
            return Err(format!("已经有「{name}」这一栏了"));
        }
        c.push(name.clone());
        Ok(())
    })?;
    emit_changed(&app);
    Ok(secs)
}

#[tauri::command]
fn plan_section_rename(app: AppHandle, old: String, new: String) -> R<Vec<String>> {
    let new = clean_section(&new)?;
    let secs = save_plan_sections(&app, |c| {
        if old == new {
            return Ok(());
        }
        if c.contains(&new) {
            return Err(format!("已经有「{new}」这一栏了"));
        }
        let i = c.iter().position(|x| *x == old).ok_or("找不到这一栏")?;
        c[i] = new.clone();
        Ok(())
    })?;
    {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        plan::rename_section(&db, &old, &new).map_err(es)?;
    }
    emit_changed(&app);
    Ok(secs)
}

/// 删除栏目：这周和以后的这一栏内容一起删掉，以前几周的留着。
#[tauri::command]
fn plan_section_delete(app: AppHandle, name: String) -> R<Vec<String>> {
    let secs = save_plan_sections(&app, |c| {
        if c.len() <= 1 {
            return Err("至少要留一栏".into());
        }
        c.retain(|x| *x != name);
        Ok(())
    })?;
    {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        plan::delete_section(&db, &name, now()).map_err(es)?;
    }
    emit_changed(&app);
    Ok(secs)
}

#[tauri::command]
fn plan_section_move(app: AppHandle, name: String, delta: i32) -> R<Vec<String>> {
    let secs = save_plan_sections(&app, |c| {
        let i = c.iter().position(|x| *x == name).ok_or("找不到这一栏")?;
        let j = i as i32 + delta;
        if j >= 0 && (j as usize) < c.len() {
            c.swap(i, j as usize);
        }
        Ok(())
    })?;
    emit_changed(&app);
    Ok(secs)
}

/// 删除栏目前问一下：这周这一栏有几行
#[tauri::command]
fn plan_section_count(st: State<AppState>, name: String) -> R<i64> {
    let db = st.db.lock().unwrap();
    plan::section_count(&db, &name, now()).map_err(es)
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
    repeat: Option<String>,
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
        // 没有时间就不能重复；没传（旧界面）就不动
        if let Some(r) = repeat {
            db::set_repeat(&db, id, if kind == Kind::None { "" } else { &r }).map_err(es)?;
        }
    }
    emit_changed(&app);
    Ok(())
}

/// 把待办拖到左边栏、日历上。to：today 今天 / tomorrow 明天 / later 待安排 / date:YYYY-MM-DD 那一天 / cat:分类名
/// 原来有时刻的保留时刻（拖到今天而那个时刻已经过了，就今天 17:00，过了 16 点就一小时后）
#[tauri::command]
fn move_item(app: AppHandle, st: State<AppState>, id: i64, to: String) -> R<db::Item> {
    let item = {
        let db = st.db.lock().unwrap();
        move_one(&db, id, &to, now())?;
        db::get(&db, id).map_err(es)?.ok_or("这条待办已经不在了")?
    };
    emit_changed(&app);
    Ok(item)
}

fn move_one(db: &rusqlite::Connection, id: i64, to: &str, t: NaiveDateTime) -> R<()> {
    let it = db::get(db, id).map_err(es)?.ok_or("这条待办已经不在了")?;
    if let Some(cat) = to.strip_prefix("cat:") {
        db.execute("UPDATE items SET category = ?2, ai_status = 'user' WHERE id = ?1", rusqlite::params![id, cat]).map_err(es)?;
    } else {
        let old = it.due_at.as_deref().and_then(parse_dt).filter(|_| it.kind != Kind::None);
        let kind = if it.kind == Kind::None { Kind::Remind } else { it.kind };
        let keep = |d: chrono::NaiveDate| {
            d.and_time(old.map(|o| o.time()).unwrap_or_else(|| {
                chrono::NaiveTime::from_hms_opt(if kind == Kind::Deadline { 18 } else { 9 }, 0, 0).unwrap()
            }))
        };
        let (kind, due) = match to {
            "later" => (Kind::None, None),
            "today" => {
                let d = old.map(|o| t.date().and_time(o.time())).filter(|d| *d > t);
                let d = d.unwrap_or_else(|| if t.hour() < 16 { t.date().and_hms_opt(17, 0, 0).unwrap() } else { timeparse::snooze_hour(t) });
                (kind, Some(d))
            }
            "tomorrow" => (kind, Some(keep(t.date() + chrono::Duration::days(1)))),
            x => {
                let d = x
                    .strip_prefix("date:")
                    .and_then(|v| chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").ok())
                    .ok_or("不认识要放到哪里")?;
                let due = keep(d);
                // 放到今天、而那个时刻已经过了：一小时后提醒
                let due = if due <= t && d == t.date() { timeparse::snooze_hour(t) } else { due };
                (kind, Some(due))
            }
        };
        if due.map(|d| d.date() < t.date()).unwrap_or(false) {
            return Err("不能放到已经过去的日子".into());
        }
        let plan = timeparse::plan_for(kind, due, t);
        db::user_update(db, id, &it.title, &it.category, &plan, t).map_err(es)?;
        if kind == Kind::None {
            db::set_repeat(db, id, "").map_err(es)?;
        }
    }
    Ok(())
}

/// 完成。重复的待办返回排好的下一次（界面上提示「下一次：…」）
#[tauri::command]
fn complete_item(app: AppHandle, st: State<AppState>, id: i64) -> R<Option<db::Item>> {
    let next = {
        let db = st.db.lock().unwrap();
        let t = now();
        let n = db::complete(&db, id, t).map_err(es)?;
        plan::on_item_done(&db, id, t).map_err(es)?;
        match n {
            Some(n) => db::get(&db, n).map_err(es)?,
            None => None,
        }
    };
    emit_changed(&app);
    Ok(next)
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
        plan::on_item_reopen(&db, id).map_err(es)?;
    }
    emit_changed(&app);
    Ok(())
}

/// 删除，返回撤销用的编号（给 undo_delete）
#[tauri::command]
fn delete_item(app: AppHandle, st: State<AppState>, id: i64) -> R<u64> {
    delete_items(app, st, vec![id])
}

/// 一次删好几条（多选、清空已完成），返回撤销用的编号
#[tauri::command]
fn delete_items(app: AppHandle, st: State<AppState>, ids: Vec<i64>) -> R<u64> {
    let tok = {
        let db = st.db.lock().unwrap();
        trash::delete(&db, &st.data_dir, &ids).map_err(es)?
    };
    emit_changed(&app);
    Ok(tok)
}

/// 清空已完成：全部删掉（可以撤销）。返回 (撤销编号, 删了几条)
#[tauri::command]
fn clear_done(app: AppHandle, st: State<AppState>) -> R<(u64, usize)> {
    let (tok, n) = {
        let db = st.db.lock().unwrap();
        let ids: Vec<i64> = {
            let mut q = db.prepare("SELECT id FROM items WHERE done = 1").map_err(es)?;
            let v = q.query_map([], |r| r.get(0)).map_err(es)?.collect::<rusqlite::Result<Vec<i64>>>().map_err(es)?;
            v
        };
        (trash::delete(&db, &st.data_dir, &ids).map_err(es)?, ids.len())
    };
    emit_changed(&app);
    Ok((tok, n))
}

/// 撤销删除
#[tauri::command]
fn undo_delete(app: AppHandle, st: State<AppState>, token: u64) -> R<usize> {
    let n = {
        let db = st.db.lock().unwrap();
        trash::restore(&db, &st.data_dir, token)?
    };
    emit_changed(&app);
    Ok(n)
}

/// 多选后一起完成（重复的照样排好下一次）。返回完成了几条
#[tauri::command]
fn bulk_complete(app: AppHandle, st: State<AppState>, ids: Vec<i64>) -> R<usize> {
    let mut n = 0;
    {
        let db = st.db.lock().unwrap();
        let t = now();
        for id in ids {
            match db::get(&db, id).map_err(es)? {
                Some(it) if !it.done => {}
                _ => continue,
            }
            db::complete(&db, id, t).map_err(es)?;
            plan::on_item_done(&db, id, t).map_err(es)?;
            n += 1;
        }
    }
    emit_changed(&app);
    Ok(n)
}

/// 多选后一起恢复成没完成
#[tauri::command]
fn bulk_reopen(app: AppHandle, st: State<AppState>, ids: Vec<i64>) -> R<usize> {
    let mut n = 0;
    {
        let db = st.db.lock().unwrap();
        let t = now();
        for id in ids {
            let Some(it) = db::get(&db, id).map_err(es)? else { continue };
            if !it.done {
                continue;
            }
            let plan = timeparse::plan_for(it.kind, it.due_at.as_deref().and_then(parse_dt), t);
            db::reopen(&db, id, plan.next_remind_at.map(|x| x.max(t))).map_err(es)?;
            plan::on_item_reopen(&db, id).map_err(es)?;
            n += 1;
        }
    }
    emit_changed(&app);
    Ok(n)
}

/// 多选后一起挪：to 和 move_item 一样（cat:分类 / today / tomorrow / later / date:YYYY-MM-DD）
#[tauri::command]
fn bulk_move(app: AppHandle, st: State<AppState>, ids: Vec<i64>, to: String) -> R<usize> {
    let mut n = 0;
    let mut err = None;
    {
        let db = st.db.lock().unwrap();
        let t = now();
        for id in ids {
            match move_one(&db, id, &to, t) {
                Ok(()) => n += 1,
                Err(e) => err = Some(e),
            }
        }
    }
    emit_changed(&app);
    match (n, err) {
        (0, Some(e)) => Err(e),
        _ => Ok(n),
    }
}

/// mode: hour（1 小时后）/ min:N（N 分钟后）/ tomorrow（推到明天，9:00 提醒）/ at:YYYY-MM-DD HH:MM（到那时再提醒）
#[tauri::command]
fn snooze_item(app: AppHandle, st: State<AppState>, id: i64, mode: String) -> R<()> {
    let t = now();
    {
        let db = st.db.lock().unwrap();
        if mode == "hour" {
            db::snooze(&db, id, timeparse::snooze_hour(t)).map_err(es)?;
        } else if let Some(m) = mode.strip_prefix("min:") {
            let m: i64 = m.parse().map_err(|_| "时间不对")?;
            db::snooze(&db, id, t + chrono::Duration::minutes(m.clamp(1, 24 * 60))).map_err(es)?;
        } else if let Some(a) = mode.strip_prefix("at:") {
            let when = parse_dt(a).ok_or("时间不对")?;
            if when <= t {
                return Err("要选一个以后的时间".into());
            }
            db::snooze_until(&db, id, when, t).map_err(es)?;
        } else {
            db::postpone_to_tomorrow(&db, id, t).map_err(es)?;
        }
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

/// 现在就收尾：在右下角弹出今天没做完的
fn open_wrapup(app: &AppHandle) -> R<()> {
    {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        wrapup::set_state(&db, now().date(), "alert").map_err(es)?;
    }
    ping_reminder(app);
    Ok(())
}

#[tauri::command]
fn wrapup_open(app: AppHandle) -> R<()> {
    open_wrapup(&app)
}

/// 提醒窗口里要显示的下班收尾
#[tauri::command]
fn wrapup_alert(st: State<AppState>) -> R<Option<wrapup::Wrapup>> {
    let friday = st.settings.lock().unwrap().plan_friday;
    let db = st.db.lock().unwrap();
    wrapup::alert(&db, now(), friday).map_err(es)
}

/// 收尾卡片上的按钮：close 收完了；tomorrow 剩下的全部推到明天再收起
#[tauri::command]
fn wrapup_act(app: AppHandle, st: State<AppState>, act: String) -> R<usize> {
    let t = now();
    let ids: Vec<i64> = {
        let db = st.db.lock().unwrap();
        if act == "tomorrow" { wrapup::left_today(&db, t).map_err(es)?.iter().map(|i| i.id).collect() } else { Vec::new() }
    };
    for id in &ids {
        move_item(app.clone(), app.state::<AppState>(), *id, "tomorrow".into())?;
    }
    {
        let db = st.db.lock().unwrap();
        wrapup::set_state(&db, t.date(), "done").map_err(es)?;
        // 周五的收尾里已经带着本周计划，收起就算回顾过了
        if plan::week_end(&db, t).map_err(es)?.is_some() {
            plan::prompt_act(&db, "end", "ok", t).map_err(es)?;
        }
    }
    emit_changed(&app);
    Ok(ids.len())
}

/// 外观：点了就生效，所有窗口一起变
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn set_look(
    app: AppHandle,
    st: State<AppState>,
    theme: Option<String>,
    accent: Option<String>,
    font_size: Option<String>,
    prio_colors: Option<std::collections::BTreeMap<String, String>>,
    prio_tint: Option<String>,
    cat_color: Option<(String, String)>,
) -> R<()> {
    {
        let mut s = st.settings.lock().unwrap();
        if let Some(m) = prio_colors {
            for (k, v) in m {
                if !v.is_empty() && !settings::is_hex_color(&v) {
                    return Err(format!("不认识的颜色：{v}"));
                }
                s.prio_colors.insert(k, v);
            }
        }
        if let Some(v) = prio_tint {
            s.prio_tint = v;
        }
        if let Some((cat, c)) = cat_color {
            if c.is_empty() {
                s.cat_colors.remove(&cat);
            } else if settings::is_hex_color(&c) {
                s.cat_colors.insert(cat, c);
            } else {
                return Err(format!("不认识的颜色：{c}"));
            }
        }
        if let Some(v) = theme {
            s.theme = v;
        }
        if let Some(v) = accent {
            s.accent = v;
        }
        if let Some(v) = font_size {
            s.font_size = v;
        }
        settings::save(&st.settings_path, &s)?;
        // 不认识的值改回默认
        let fixed = settings::load(&st.settings_path);
        (s.theme, s.accent, s.font_size) = (fixed.theme, fixed.accent, fixed.font_size);
        (s.prio_colors, s.prio_tint, s.cat_colors) = (fixed.prio_colors, fixed.prio_tint, fixed.cat_colors);
    }
    apply_look(&app);
    let _ = app.emit("settings-changed", ());
    Ok(())
}

/// 桌面小窗：on 打开/收起，top 钉在最前面
#[tauri::command]
fn widget_set(app: AppHandle, on: Option<bool>, top: Option<bool>) -> R<()> {
    set_widget(&app, on, top)
}

/// 桌面小窗的列表。extra：在小窗里记的（小窗自己记着 id）
#[tauri::command]
fn widget_items(st: State<AppState>, extra: Vec<i64>) -> R<Vec<db::Item>> {
    let db = st.db.lock().unwrap();
    db::widget_list(&db, &extra, now()).map_err(es)
}

/// 小窗收成一条竖边 / 展开
#[tauri::command]
fn widget_fold(app: AppHandle, st: State<AppState>, fold: bool) -> R<()> {
    {
        let mut s = st.settings.lock().unwrap();
        if s.widget_folded == fold {
            return Ok(());
        }
        s.widget_folded = fold;
        settings::save(&st.settings_path, &s)?;
    }
    if let Some(w) = app.get_webview_window("widget") {
        fold_widget(&w, fold);
    }
    let _ = app.emit("settings-changed", ());
    Ok(())
}

/// 小窗的底色、不透明度：点了就生效
#[tauri::command]
fn widget_look(app: AppHandle, st: State<AppState>, color: Option<String>, opacity: Option<i64>) -> R<()> {
    {
        let mut s = st.settings.lock().unwrap();
        if let Some(c) = color {
            if !settings::WIDGET_COLORS.contains(&c.as_str()) {
                return Err(format!("不认识的颜色：{c}"));
            }
            s.widget_color = c;
        }
        if let Some(o) = opacity {
            s.widget_opacity = o.clamp(30, 100);
        }
        settings::save(&st.settings_path, &s)?;
    }
    let _ = app.emit("settings-changed", ());
    Ok(())
}

/// 自检用：窗口内容区多大（逻辑像素）
#[tauri::command]
fn window_size(app: AppHandle, label: String) -> Option<(f64, f64)> {
    let w = app.get_webview_window(&label)?;
    let sf = w.scale_factor().ok()?;
    let sz = w.inner_size().ok()?;
    Some((sz.width as f64 / sf, sz.height as f64 / sf))
}

/// 自检用：窗口现在是不是显示着
#[tauri::command]
fn window_visible(app: AppHandle, label: String) -> bool {
    app.get_webview_window(&label).and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// 在小窗里点了一条：打开主窗口，跳到这一条
#[tauri::command]
fn open_item(app: AppHandle, id: i64) {
    show_main(&app);
    let _ = app.emit_to("main", "reveal-item", id);
}

/// 提醒窗口按内容调整高度，放到主屏幕右下角并显示（不抢焦点）。
#[tauri::command]
fn fit_reminder(app: AppHandle, height: f64) -> R<()> {
    let w = app.get_webview_window("reminder").ok_or("找不到提醒窗口")?;
    let z = zoom(&app);
    let (wd, h) = (380.0 * z, height.clamp(120.0, 560.0) * z);
    w.set_size(LogicalSize::new(wd, h)).map_err(es)?;
    if let Ok(Some(m)) = w.primary_monitor() {
        let sf = m.scale_factor();
        let (ms, mp) = (m.size(), m.position());
        let (pw, ph) = ((wd * sf) as i32, (h * sf) as i32);
        let x = mp.x + ms.width as i32 - pw - (16.0 * sf) as i32;
        let y = mp.y + ms.height as i32 - ph - (72.0 * sf) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    w.show().map_err(es)?;
    let _ = w.set_always_on_top(true);
    Ok(())
}

#[tauri::command]
async fn toggle_pin(app: AppHandle, id: i64) -> R<bool> {
    let pinned = {
        let st = app.state::<AppState>();
        let db = st.db.lock().unwrap();
        let it = db::get(&db, id).map_err(es)?.ok_or("找不到这条待办")?;
        db::set_pinned(&db, id, !it.pinned).map_err(es)?;
        !it.pinned
    };
    emit_changed(&app);
    Ok(pinned)
}

#[tauri::command]
async fn list_range(app: AppHandle, start: String, end: String) -> R<Vec<db::Item>> {
    let st = app.state::<AppState>();
    let db = st.db.lock().unwrap();
    db::range(&db, &start, &end).map_err(es)
}

/// 日历上自己加的事件（含两头的日期范围）
#[tauri::command]
async fn event_list(app: AppHandle, start: String, end: String) -> R<Vec<events::Event>> {
    let st = app.state::<AppState>();
    let db = st.db.lock().unwrap();
    events::range(&db, &start, &end)
}

#[tauri::command]
async fn event_save(
    app: AppHandle,
    id: Option<i64>,
    title: String,
    start: String,
    end: String,
    color: String,
    yearly: bool,
) -> R<i64> {
    let st = app.state::<AppState>();
    let db = st.db.lock().unwrap();
    events::save(&db, id, &title, &start, &end, &color, yearly, now())
}

#[tauri::command]
async fn event_delete(app: AppHandle, id: i64) -> R<()> {
    let st = app.state::<AppState>();
    let db = st.db.lock().unwrap();
    events::delete(&db, id).map_err(es)
}

/// 主窗口固定在最前面（会记住）。
#[tauri::command]
async fn set_main_on_top(app: AppHandle, on: bool) -> R<()> {
    if let Some(w) = app.get_webview_window("main") {
        w.set_always_on_top(on).map_err(es)?;
    }
    let st = app.state::<AppState>();
    let mut s = st.settings.lock().unwrap();
    s.main_on_top = on;
    settings::save(&st.settings_path, &s)
}

#[tauri::command]
async fn hotkey_error(app: AppHandle) -> Option<String> {
    app.state::<AppState>().hotkey_error.lock().unwrap().clone()
}

#[tauri::command]
async fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

async fn find_update(app: &AppHandle) -> R<Option<UpdateInfo>> {
    let current = app.package_info().version.to_string();
    let found = update::check(&current).await?;
    let info = found.as_ref().map(|f| UpdateInfo { version: f.version.clone(), notes: f.notes.clone() });
    *app.state::<AppState>().update.lock().unwrap() = info.clone();
    *app.state::<AppState>().update_found.lock().unwrap() = found;
    Ok(info)
}

#[tauri::command]
async fn check_update(app: AppHandle) -> R<Option<UpdateInfo>> {
    find_update(&app).await
}

/// 后台已经发现的新版本（主窗口打开时用来显示提示条）。
#[tauri::command]
async fn pending_update(app: AppHandle) -> Option<UpdateInfo> {
    app.state::<AppState>().update.lock().unwrap().clone()
}

/// 下载并安装新版本。Windows 装好后自动重新打开；Mac 换好后自动重新打开，
/// 换不了时打开安装包，返回一句提示让用户自己拖进"应用程序"。
#[tauri::command]
async fn install_update(app: AppHandle) -> R<Option<String>> {
    let mut found = app.state::<AppState>().update_found.lock().unwrap().clone();
    if found.is_none() {
        find_update(&app).await?;
        found = app.state::<AppState>().update_found.lock().unwrap().clone();
    }
    let found = found.ok_or("已经是最新版本")?;
    let path = update::download(&found.asset).await?;
    match update::install(&path)? {
        update::Installed::Restarting => {
            save_widget_rect(&app);
            app.exit(0);
            Ok(None)
        }
        update::Installed::OpenedPackage => Ok(Some(
            "已经打开新版本的安装包：请先退出随手记，再把 QuickNote 拖到“应用程序”里替换旧版本。".into(),
        )),
    }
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
fn save_settings(app: AppHandle, st: State<AppState>, mut s: settings::Settings) -> R<()> {
    let old = st.settings.lock().unwrap().clone();
    // 分类、周计划栏目在别处单独增删改，这里不覆盖
    s.categories = old.categories.clone();
    s.plan_sections = old.plan_sections.clone();
    // 备份文件夹、开机启动、关窗提示也在别处单独改
    s.backup_dir = old.backup_dir.clone();
    s.close_hint_done = old.close_hint_done;
    // 「窗口置顶」在主窗口右上角点，设置页开着时点了也不能被冲掉
    s.main_on_top = old.main_on_top;
    // 桌面小窗在小窗上、托盘里随时改，设置页里也是点了就生效
    s.widget_on = old.widget_on;
    s.widget_top = old.widget_top;
    s.widget_rect = old.widget_rect.clone();
    s.widget_folded = old.widget_folded;
    s.widget_color = old.widget_color.clone();
    s.widget_opacity = old.widget_opacity;
    // 外观在设置页里点了就生效（set_look），这里不覆盖
    s.theme = old.theme.clone();
    s.accent = old.accent.clone();
    s.font_size = old.font_size.clone();
    s.prio_colors = old.prio_colors.clone();
    s.prio_tint = old.prio_tint.clone();
    s.cat_colors = old.cat_colors.clone();
    let autostart_changed = s.autostart != old.autostart;
    if (&s.hotkey, &s.hotkey_main, &s.hotkey_widget) != (&old.hotkey, &old.hotkey_main, &old.hotkey_widget) {
        if s.hotkey.trim().is_empty() {
            return Err("「记一条」的快捷键不能空着".into());
        }
        if let Err(e) = register_hotkeys(&app, &s.hotkey, &s.hotkey_main, &s.hotkey_widget) {
            let _ = register_hotkeys(&app, &old.hotkey, &old.hotkey_main, &old.hotkey_widget);
            return Err(e);
        }
        *st.hotkey_error.lock().unwrap() = None;
    }
    let auto = s.autostart;
    settings::save(&st.settings_path, &s)?;
    *st.settings.lock().unwrap() = s;
    if autostart_changed {
        let _ = set_autostart(&app, auto);
    }
    let _ = app.emit("settings-changed", ());
    {
        let db = st.db.lock().unwrap();
        let _ = db::requeue_ai(&db);
    }
    Ok(())
}

/// 从服务商那里取可用的模型列表（OpenAI 兼容的 GET /models）。
#[tauri::command]
async fn list_models(cfg: settings::ProviderCfg) -> R<Vec<String>> {
    ai::list_models(&cfg).await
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
    let no_time_today = app.state::<AppState>().settings.lock().unwrap().no_time_today;
    let plan = timeparse::plan_with(&p, t, no_time_today);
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

/// 自检进行到哪一步了（卡住时写进结果里，方便知道是哪一步）
static SELFTEST_AT: Mutex<String> = Mutex::new(String::new());

#[tauri::command]
async fn selftest_step(log: String) {
    *SELFTEST_AT.lock().unwrap() = log;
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
            std::thread::sleep(Duration::from_secs(280));
            let at = SELFTEST_AT.lock().map(|s| s.clone()).unwrap_or_default();
            let _ = std::fs::write(&p, format!("TIMEOUT：280 秒内界面没有报告结果（命令调用可能卡住了）\n{at}\n"));
            std::process::exit(3);
        });
    }
}

pub fn run() {
    start_selftest_watchdog();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        on_hotkey(app, shortcut.id());
                    }
                })
                .build(),
        )
        .setup(|app| {
            // 自检每次用一个全新的空目录：结果不受上一次自检留下的数据影响，也不会碰到真实数据
            let dir = match selftest_path() {
                Some(_) => std::env::temp_dir().join(format!("quicknote-selftest-{}", std::process::id())),
                None => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&dir)?;
            let conn = db::open(&dir.join("quicknote.db"))?;
            let data_dir = dir.clone();
            let settings_path = dir.join("settings.json");
            let s = settings::load(&settings_path);
            if !settings_path.exists() {
                let _ = settings::save(&settings_path, &s);
            }
            let clip_state = Arc::new(Mutex::new(clip::ClipState::default()));
            clip::start(clip_state.clone());
            let (hotkey, autostart, on_top) = (s.hotkey.clone(), s.autostart, s.main_on_top);
            let (hk_main, hk_widget) = (s.hotkey_main.clone(), s.hotkey_widget.clone());
            trash::purge(&data_dir);
            // 上次正在写简报时软件退出了：清掉「正在写」的记号，今天照样会弹
            let _ = conn.execute("DELETE FROM kv WHERE key LIKE 'brief-state:%' AND value = 'making'", []);
            app.manage(AppState {
                db: Mutex::new(conn),
                settings: Mutex::new(s),
                settings_path,
                clip: clip_state,
                update: Mutex::new(None),
                update_found: Mutex::new(None),
                hotkey_error: Mutex::new(None),
                data_dir,
                tray_status: Mutex::new(None),
                tray_auto: Mutex::new(None),
                tray_widget: Mutex::new(None),
                widget_dirty: Mutex::new(false),
                tray_hint: Mutex::new(false),
                backup_error: Mutex::new(None),
            });

            let handle = app.handle().clone();
            if let Err(e) = register_hotkeys(&handle, &hotkey, &hk_main, &hk_widget) {
                eprintln!("快捷键注册失败：{e}");
                *handle.state::<AppState>().hotkey_error.lock().unwrap() = Some(format!("{e}。请到设置里换一个。"));
            }
            if autostart {
                let _ = app.autolaunch().enable();
            }
            create_windows(&handle)?;
            apply_look(&handle);
            build_tray(&handle)?;
            if on_top {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_always_on_top(true);
                }
            }
            // 启动 20 秒后检查一次更新，之后每 6 小时检查一次
            if selftest_path().is_none() {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio_sleep(20).await;
                    loop {
                        if let Ok(Some(info)) = find_update(&h).await {
                            let _ = h.emit("update-available", info);
                        }
                        tokio_sleep(6 * 3600).await;
                    }
                });
            }
            // 节假日安排：启动 1 分钟后、之后每天到 GitHub 取一次最新的
            if selftest_path().is_none() {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio_sleep(60).await;
                    loop {
                        let dir = h.state::<AppState>().data_dir.clone();
                        if let Ok(true) = holidays::refresh(&dir).await {
                            let _ = h.emit("holidays-changed", ());
                        }
                        tokio_sleep(24 * 3600).await;
                    }
                });
            }
            if !std::env::args().any(|a| a == "--hidden") {
                show_main(&handle);
            }
            // 桌面小窗（自检时由自检自己打开）
            if handle.state::<AppState>().settings.lock().unwrap().widget_on && selftest_path().is_none() {
                if let Some(w) = handle.get_webview_window("widget") {
                    let _ = w.show();
                }
            }

            // 每 2 秒看一眼桌面小窗：该开着却看不见了就找回来（自检时小窗由自检自己开关，不管）
            if selftest_path().is_none() {
                let h = handle.clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(Duration::from_secs(2));
                    guard_widget(&h);
                });
            }
            // 每 20 秒检查一次到点的提醒；启动时立刻检查，补上关机期间错过的
            std::thread::spawn(move || loop {
                tick(&handle);
                std::thread::sleep(Duration::from_secs(20));
            });
            Ok(())
        })
        .on_window_event(|w, ev| {
            if w.label() == "widget" && matches!(ev, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
                remember_widget_rect(w);
            }
            // 关窗口只是隐藏，软件留在托盘里继续提醒
            if let WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                if w.label() == "widget" {
                    let _ = set_widget(w.app_handle(), Some(false), None);
                    return;
                }
                let _ = w.hide();
                // 第一次关掉主窗口：右下角说一声还在后台运行，到点照样提醒
                if w.label() == "main" {
                    let app = w.app_handle();
                    let st = app.state::<AppState>();
                    let first = {
                        let mut s = st.settings.lock().unwrap();
                        let first = !s.close_hint_done;
                        if first {
                            s.close_hint_done = true;
                            let _ = settings::save(&st.settings_path, &s);
                        }
                        first
                    };
                    if first && selftest_path().is_none() {
                        *st.tray_hint.lock().unwrap() = true;
                        ping_reminder(app);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            add_item,
            follow_up,
            stop_wait,
            log_add,
            log_edit,
            log_delete,
            input_intent,
            edit_propose,
            edit_apply,
            ask_question,
            fit_capture,
            voice_ready,
            transcribe,
            fake_mic,
            daily_brief,
            refresh_brief,
            search_all,
            move_item,
            plan_move,
            focus_get,
            inbox_split,
            inbox_looks_multi,
            inbox_save,
            open_inbox,
            report_get,
            report_ai,
            focus_act,
            period_review,
            review_summarize,
            brief_alert,
            brief_act,
            set_prio,
            prio_refresh,
            advise_get,
            overload_act,
            sugg_act,
            sugg_refresh,
            week_insight,
            week_refresh,
            nudge_act,
            plan_draft,
            backup_state,
            backup_now,
            backup_pick_file,
            backup_restore,
            backup_choose_dir,
            backup_open_dir,
            reveal_path,
            export_data,
            autostart_state,
            item_detail,
            set_note,
            sub_add,
            sub_toggle,
            sub_edit,
            sub_delete,
            attach_pick,
            attach_paths,
            attach_image,
            attachment_thumb,
            attachment_open,
            attachment_delete,
            autostart_set,
            tray_hint,
            tray_hint_ok,
            list_items,
            delete_items,
            clear_done,
            undo_delete,
            bulk_complete,
            bulk_reopen,
            bulk_move,
            counts,
            update_item,
            complete_item,
            reopen_item,
            delete_item,
            snooze_item,
            alerting_items,
            hide_window,
            open_main,
            event_list,
            event_save,
            event_delete,
            widget_set,
            widget_alive,
            widget_items,
            widget_fold,
            widget_look,
            window_size,
            set_look,
            wrapup_open,
            wrapup_alert,
            wrapup_act,
            window_visible,
            open_item,
            fit_reminder,
            capture_prefill,
            get_settings,
            save_settings,
            test_ai,
            list_models,
            preview_item,
            stats,
            plan_week,
            plan_history,
            holidays,
            plan_add,
            plan_edit,
            plan_toggle,
            plan_delete,
            plan_restore,
            plan_set_remind,
            plan_clear_remind,
            plan_prompts,
            plan_prompt_act,
            plan_section_add,
            plan_section_rename,
            plan_section_delete,
            plan_section_move,
            plan_section_count,
            rename_item,
            add_category,
            rename_category,
            delete_category,
            move_category,
            toggle_pin,
            list_range,
            set_main_on_top,
            app_version,
            hotkey_error,
            check_update,
            pending_update,
            install_update,
            selftest_mode,
            ping_async,
            ping_sync,
            selftest_step,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_window_does_not_wrap_at_midnight() {
        let t = |s: &str| parse_dt(s).unwrap();
        let at = |h| chrono::NaiveTime::from_hms_opt(h, 0, 0).unwrap();
        assert!(brief_window(t("2026-12-01 10:00"), at(10)) && brief_window(t("2026-12-01 14:59"), at(10)));
        assert!(!brief_window(t("2026-12-01 09:59"), at(10)) && !brief_window(t("2026-12-01 15:00"), at(10)));
        // 设在晚上 8 点以后的也要弹
        assert!(brief_window(t("2026-12-01 20:30"), at(20)) && brief_window(t("2026-12-01 23:59"), at(21)));
    }
}
