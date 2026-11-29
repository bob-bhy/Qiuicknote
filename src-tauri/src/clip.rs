//! 剪贴板：10 秒内刚复制过的文字，打开快捷键弹窗时自动填进去。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ClipState {
    text: String,
    changed: Option<Instant>,
}

pub fn start(state: Arc<Mutex<ClipState>>) {
    std::thread::spawn(move || {
        let Ok(mut cb) = arboard::Clipboard::new() else { return };
        let mut first = true;
        loop {
            if let Ok(t) = cb.get_text() {
                let mut s = state.lock().unwrap();
                if t != s.text {
                    s.text = t;
                    // 启动时剪贴板里原有的内容不算「刚复制」
                    s.changed = if first { None } else { Some(Instant::now()) };
                }
            }
            first = false;
            std::thread::sleep(Duration::from_millis(800));
        }
    });
}

/// 取出 10 秒内刚复制的文字（取一次就作废，避免下次误带）。
pub fn take_fresh(state: &Mutex<ClipState>) -> Option<String> {
    let mut s = state.lock().unwrap();
    let fresh = s.changed.map(|t| t.elapsed() <= Duration::from_secs(10)).unwrap_or(false);
    s.changed = None;
    if !fresh {
        return None;
    }
    let t = s.text.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.chars().take(500).collect())
    }
}
