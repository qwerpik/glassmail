mod config;
mod desktop;
mod fetch;
mod imap_fetch;
mod import;
mod maildir;
mod pop3;
mod secrets;
mod store;
mod watch;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, mpsc},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

/// Attachments glassmail won't open itself: things that run. They can still be saved.
const PROGRAMS: &[&str] = &[
    "appimage", "bat", "bin", "cmd", "com", "deb", "desktop", "exe", "flatpakref", "jar", "js", "msi", "pl", "ps1", "py",
    "rb", "rpm", "run", "scr", "sh", "vbs",
];

/// Wakes the mail checker before its next scheduled check.
static WAKE: OnceLock<Mutex<mpsc::Sender<()>>> = OnceLock::new();
/// The last check's outcome, for a window that opens after it was sent.
static STATUS: Mutex<Option<MailStatus>> = Mutex::new(None);

#[derive(Serialize, Clone)]
#[serde(tag = "state", rename_all = "lowercase")]
enum MailStatus {
    Checking,
    Done { at: String, new: usize },
    Error { message: String },
}

#[derive(Serialize)]
struct SetupState {
    configured: bool,
    /// A config file that exists but can't be read; shown instead of setup.
    error: Option<String>,
    detected: import::Detected,
    theme: config::Theme,
}

#[derive(Deserialize)]
struct SetupRequest {
    account: Option<config::Account>,
    password: Option<String>,
    /// Evolution's account id, to take its saved password and to switch it off.
    evolution: Option<String>,
    maildir: Option<String>,
    import: Vec<String>,
    stop_evolution: bool,
    theme: config::Theme,
}

#[tauri::command]
async fn setup_state() -> Result<SetupState, String> {
    blocking(|| {
        let config = config::get();
        let configured = std::env::var_os("GLASSMAIL_MAILDIR").is_some()
            || config.as_ref().is_ok_and(|c| c.account.is_some() || c.maildir.is_some());
        Ok(SetupState {
            configured,
            error: config.as_ref().err().cloned(),
            detected: if configured { import::Detected::default() } else { import::detect() },
            theme: config.map(|c| c.look.theme).unwrap_or_default(),
        })
    })
    .await
}

#[tauri::command]
async fn test_account(
    account: config::Account,
    password: Option<String>,
    evolution: Option<String>,
) -> Result<String, String> {
    blocking(move || fetch::test(&account, &password_for(password, evolution.as_deref(), &account.address)?)).await
}

#[tauri::command]
async fn finish_setup(app: AppHandle, request: SetupRequest) -> Result<import::Imported, String> {
    blocking(move || {
        if let Some(account) = &request.account {
            let password = password_for(request.password.clone(), request.evolution.as_deref(), &account.address)?;
            secrets::store(&account.address, &password)?;
        }
        let imported = if request.account.is_some() { import::import(&request.import)? } else { Default::default() };
        if request.stop_evolution
            && let Some(source) = &request.evolution
        {
            import::disable_evolution(source)?;
        }
        config::update(|c| {
            c.account = request.account.clone();
            c.maildir = request.maildir.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(expand_home);
            c.look.theme = request.theme;
        })?;
        watch::watch(app, &maildir::root());
        wake();
        Ok(imported)
    })
    .await
}

#[tauri::command]
async fn get_settings() -> Result<config::Config, String> {
    blocking(config::get).await
}

/// Saves the settings window. A new password (or a new address, which needs
/// one) goes to the keyring; the rest to config.toml.
#[tauri::command]
async fn save_settings(app: AppHandle, settings: config::Config, password: Option<String>) -> Result<(), String> {
    blocking(move || {
        let before = config::get()?;
        let password = password.filter(|p| !p.is_empty());
        if let Some(account) = &settings.account {
            let moved = before.account.as_ref().is_none_or(|a| a.address != account.address);
            match (&password, moved) {
                (Some(p), _) => secrets::store(&account.address, p)?,
                (None, true) => return Err(format!("Enter the password for {}", account.address)),
                (None, false) => {}
            }
        }
        let new_root = settings.maildir != before.maildir || settings.account.is_some() != before.account.is_some();
        config::update(|c| *c = settings)?;
        if new_root {
            watch::watch(app, &maildir::root());
        }
        wake();
        Ok(())
    })
    .await
}

#[tauri::command]
async fn trust_sender(address: String) -> Result<(), String> {
    blocking(move || {
        let address = address.trim().to_lowercase();
        config::update(|c| {
            if !address.is_empty() && !c.pictures.trusted.contains(&address) {
                c.pictures.trusted.push(address);
            }
        })
    })
    .await
}

#[tauri::command]
async fn move_message(folder: String, id: String, to: String) -> Result<(), String> {
    blocking(move || maildir::move_to(&folder, &id, &to)).await
}

#[tauri::command]
async fn empty_folder(folder: String) -> Result<usize, String> {
    blocking(move || maildir::empty(&folder)).await
}

/// Opens a link from a message in the browser (or mail app for mailto:).
#[tauri::command]
fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    let lower = url.trim().to_lowercase();
    if !["http://", "https://", "mailto:"].iter().any(|s| lower.starts_with(s)) {
        return Err("Only web and mail links open from messages".into());
    }
    app.opener().open_url(url.trim(), None::<&str>).map_err(|e| e.to_string())
}

/// Opens an attachment with its usual app, from a private copy in the cache.
#[tauri::command]
async fn open_attachment(app: AppHandle, folder: String, id: String, index: usize) -> Result<(), String> {
    let path = blocking(move || {
        let (name, bytes) = maildir::attachment(&folder, &id, index)?;
        let name = safe_name(&name);
        let ext = Path::new(&name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if PROGRAMS.contains(&ext.as_str()) {
            return Err(format!("glassmail doesn't open programs from mail (.{ext}). Save it if you trust the sender."));
        }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
        let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("glassmail/attachments").join(stamp.to_string());
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path)
    })
    .await?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

/// Saves an attachment to Downloads (never over an existing file); returns its path.
#[tauri::command]
async fn save_attachment(folder: String, id: String, index: usize) -> Result<String, String> {
    blocking(move || {
        let (name, bytes) = maildir::attachment(&folder, &id, index)?;
        let dir = dirs::download_dir().or_else(dirs::home_dir).ok_or("No Downloads folder")?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = free_path(&dir, &safe_name(&name));
        fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

#[tauri::command]
fn reveal(app: AppHandle, path: String) -> Result<(), String> {
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

/// A file name from a message, made safe to write: no folders, no control characters.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base.chars().filter(|c| !c.is_control()).collect::<String>().trim().trim_start_matches('.').to_string();
    if clean.is_empty() { "attachment".into() } else { clean }
}

/// `dir/name`, or `dir/name (2).ext` and so on when that's taken.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    if !path.exists() {
        return path;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(path)
}

#[tauri::command]
fn check_mail() {
    wake();
}

#[tauri::command]
fn mail_status() -> Option<MailStatus> {
    STATUS.lock().ok()?.clone()
}

#[tauri::command]
async fn list_folders() -> Result<Vec<maildir::Folder>, String> {
    blocking(maildir::folders).await
}

#[tauri::command]
async fn list_messages(folder: String) -> Result<Vec<maildir::Summary>, String> {
    blocking(move || maildir::list(&folder)).await
}

#[tauri::command]
async fn get_message(folder: String, id: String) -> Result<maildir::Full, String> {
    blocking(move || maildir::get(&folder, &id)).await
}

#[tauri::command]
async fn set_flags(folder: String, id: String, add: String, remove: String) -> Result<(), String> {
    blocking(move || maildir::set_flags(&folder, &id, &add, &remove)).await
}

#[tauri::command]
async fn desktop() -> Result<desktop::Desktop, String> {
    blocking(|| Ok(desktop::read())).await
}

/// A password just typed, else the one Evolution saved for the account,
/// else the one glassmail already keeps for this address.
fn password_for(typed: Option<String>, evolution: Option<&str>, address: &str) -> Result<String, String> {
    match (typed.filter(|p| !p.is_empty()), evolution) {
        (Some(p), _) => Ok(p),
        (None, Some(source)) => secrets::evolution_password(source),
        (None, None) => secrets::password(address).map_err(|_| "Enter the password for this account".to_string()),
    }
}

/// `~/Mail` → `/home/you/Mail`.
fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None => PathBuf::from(path),
    }
}

fn wake() {
    if let Some(Ok(tx)) = WAKE.get().map(|m| m.lock()) {
        let _ = tx.send(());
    }
}

/// Checks the account now and every `check_minutes`, or sooner when woken.
fn checker(app: AppHandle, wake: mpsc::Receiver<()>) {
    loop {
        let account = config::get().ok().and_then(|c| c.account);
        if let Some(account) = &account
            && std::env::var_os("GLASSMAIL_MAILDIR").is_none()
        {
            publish(&app, MailStatus::Checking);
            let status = match secrets::password(&account.address).and_then(|p| fetch::check(account, &p)) {
                Ok(report) => {
                    notify(&app, &report.new);
                    MailStatus::Done { at: chrono::Local::now().format("%H:%M").to_string(), new: report.new.len() }
                }
                Err(message) => MailStatus::Error { message },
            };
            publish(&app, status);
        }
        let minutes = account.map_or(60, |a| a.check_minutes.max(1));
        let _ = wake.recv_timeout(Duration::from_secs(u64::from(minutes) * 60));
    }
}

fn publish(app: &AppHandle, status: MailStatus) {
    if let Ok(mut last) = STATUS.lock() {
        *last = Some(status.clone());
    }
    let _ = app.emit("mail-status", status);
}

fn notify(app: &AppHandle, new: &[String]) {
    let body = match new {
        [] => return,
        [one] => one.clone(),
        many => format!("{} new messages", many.len()),
    };
    let _ = app.notification().builder().title("glassmail").body(body).show();
}

/// File IO, network, MIME parsing and image work: keep it off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let (tx, rx) = mpsc::channel();
            let _ = WAKE.set(Mutex::new(tx));
            let handle = app.handle().clone();
            std::thread::spawn(move || checker(handle, rx));
            let root = maildir::root();
            if root.is_dir() {
                watch::watch(app.handle().clone(), &root);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            setup_state,
            test_account,
            finish_setup,
            get_settings,
            save_settings,
            trust_sender,
            move_message,
            empty_folder,
            open_link,
            open_attachment,
            save_attachment,
            reveal,
            check_mail,
            mail_status,
            list_folders,
            list_messages,
            get_message,
            set_flags,
            desktop
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
