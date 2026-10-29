mod config;
mod desktop;
mod fetch;
mod import;
mod maildir;
mod pop3;
mod secrets;
mod store;

use std::{
    path::PathBuf,
    sync::{Mutex, OnceLock, mpsc},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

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
    blocking(move || fetch::test(&account, &password_for(password, evolution.as_deref())?)).await
}

#[tauri::command]
async fn finish_setup(request: SetupRequest) -> Result<import::Imported, String> {
    blocking(move || {
        if let Some(account) = &request.account {
            let password = password_for(request.password.clone(), request.evolution.as_deref())?;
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
        wake();
        Ok(imported)
    })
    .await
}

#[tauri::command]
async fn set_theme(theme: config::Theme) -> Result<(), String> {
    blocking(move || config::update(|c| c.look.theme = theme)).await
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

/// A password typed in setup, or the one Evolution saved for the account.
fn password_for(typed: Option<String>, evolution: Option<&str>) -> Result<String, String> {
    match (typed.filter(|p| !p.is_empty()), evolution) {
        (Some(p), _) => Ok(p),
        (None, Some(source)) => secrets::evolution_password(source),
        (None, None) => Err("Enter the password for this account".into()),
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            setup_state,
            test_account,
            finish_setup,
            set_theme,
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
