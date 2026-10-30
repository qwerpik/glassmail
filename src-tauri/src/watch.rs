//! Watching the Maildir, so mail that arrives, or changes in another app or
//! by hand, shows up at once instead of on the next minute's refresh.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::Duration,
};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind};
use tauri::{AppHandle, Emitter};

/// The one active watcher; replacing it stops the old one and its thread.
static WATCHER: Mutex<Option<RecommendedWatcher>> = Mutex::new(None);

/// Watches every Maildir in `roots` and sends `mail-changed` (bursts merged)
/// when files come, go or are renamed (Maildir flags live in file names).
pub fn watch(app: AppHandle, roots: &[PathBuf]) {
    let (tx, rx) = mpsc::channel::<()>();
    let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else { return };
        let relevant = matches!(event.kind, EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)));
        // Files in tmp/ are still being written; their move to new/ is what counts.
        let outside_tmp = event.paths.iter().any(|p| p.parent().and_then(Path::file_name).is_none_or(|d| d != "tmp"));
        if relevant && outside_tmp {
            let _ = tx.send(());
        }
    });
    let Ok(mut watcher) = watcher else { return };
    for root in roots {
        let _ = watcher.watch(root, RecursiveMode::Recursive);
    }
    if let Ok(mut current) = WATCHER.lock() {
        *current = Some(watcher);
    }
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}
            let _ = app.emit("mail-changed", ());
        }
    });
}
