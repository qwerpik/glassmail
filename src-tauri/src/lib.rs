#[cfg(target_os = "android")]
mod android;
mod config;
mod desktop;
mod discovery;
mod fetch;
mod imap_fetch;
mod imap_sync;
mod import;
mod index;
mod maildir;
mod openpgp;
mod pop3;
mod secrets;
mod send;
mod store;
mod tls;
mod watch;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

/// Attachments Origami won't open itself: things that run. They can still be saved.
const PROGRAMS: &[&str] = &[
    "appimage", "bat", "bin", "cmd", "com", "deb", "desktop", "exe", "flatpakref", "jar", "js", "msi", "pl", "ps1", "py",
    "rb", "rpm", "run", "scr", "sh", "vbs",
];

#[cfg(windows)]
const WINDOWS_PROGRAMS: &[&str] = &[
    "appinstaller", "appx", "appxbundle", "cpl", "hta", "inf", "jse", "lnk", "msc", "msix", "msixbundle", "pif",
    "reg", "scf", "url", "vbe", "wsf", "wsh",
];

/// Wakes the mail checker before its next scheduled check.
static WAKE: OnceLock<Mutex<mpsc::Sender<CheckRequest>>> = OnceLock::new();

enum CheckRequest {
    All,
    Account(uuid::Uuid),
}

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

/// A file picked to attach: where it is, and what to show for it.
#[derive(Serialize)]
struct FileInfo {
    path: String,
    name: String,
    size: u64,
}

#[tauri::command]
async fn setup_state(app: AppHandle) -> Result<SetupState, String> {
    #[cfg(not(target_os = "android"))]
    let _ = &app;
    blocking(move || {
        let config = config::get();
        let configured = crate::config::env("MAILDIR").is_some()
            || config.as_ref().is_ok_and(|c| !c.accounts.is_empty() || c.maildir.is_some());
        #[cfg(target_os = "android")]
        if config.as_ref().is_ok_and(|c| !c.accounts.is_empty()) {
            request_notifications(&app);
        }
        Ok(SetupState {
            configured,
            error: config.as_ref().err().cloned(),
            detected: if configured { import::Detected::default() } else { import::detect() },
            theme: config.map(|c| c.look.theme).unwrap_or_default(),
        })
    })
    .await
}

/// Logs in to the incoming and the sending server, without fetching or sending.
#[tauri::command]
async fn test_account(
    account: config::Account,
    password: Option<String>,
    evolution: Option<String>,
) -> Result<String, String> {
    blocking(move || {
        let mut account = account;
        if account.smtp.host.trim().is_empty() {
            account.smtp = account.guess_smtp();
        }
        let password = password_for(password, evolution.as_deref(), &account.address)?;
        let incoming = fetch::test(&account, &password)?;
        match send::test(&account, &password) {
            Ok(outgoing) => Ok(format!("{incoming} {outgoing}")),
            Err(e) => Err(format!("{incoming} But sending doesn’t work yet: {e}")),
        }
    })
    .await
}

#[tauri::command]
async fn discover_account(
    address: String,
    name: String,
    password: String,
    progress: tauri::ipc::Channel<discovery::Progress>,
) -> Result<config::Account, discovery::Failure> {
    discovery::discover(&address, name, password, |state| {
        let _ = progress.send(state);
    }).await
}

#[tauri::command]
async fn check_account_password(account: config::Account, password: String) -> Result<(), discovery::Failure> {
    discovery::check_password(account, password).await
}

#[tauri::command]
async fn finish_setup(app: AppHandle, request: SetupRequest) -> Result<import::Imported, String> {
    blocking(move || {
        #[cfg(target_os = "android")]
        let has_account = request.account.is_some();
        let imported = persist_setup(request, secrets::store)?;
        #[cfg(target_os = "android")]
        {
            if has_account {
                request_notifications(&app);
            }
            android::sync_background_check();
        }
        watch_all(app);
        wake();
        Ok(imported)
    })
    .await
}

fn persist_setup(request: SetupRequest, store_password: impl FnOnce(&str, &str) -> Result<(), String>) -> Result<import::Imported, String> {
    let mut account = request.account;
    let imported = if let Some(account) = &mut account {
        let password = password_for(request.password, request.evolution.as_deref(), &account.address)?;
        store_password(&account.address, &password)?;
        let id = uuid::Uuid::new_v4();
        account.id = Some(id);
        let occupied = config::get()?.accounts.into_iter().map(|a| a.store).collect();
        account.store = config::reserve_store(&config::data_dir(), id, &occupied, true).map_err(|e| e.to_string())?;
        import::import(account, &request.import)?
    } else {
        Default::default()
    };
    if request.stop_evolution
        && let Some(source) = &request.evolution
    {
        import::disable_evolution(source)?;
    }
    config::update(|c| {
        c.accounts = account.into_iter().collect();
        c.maildir = request.maildir.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(expand_home);
        c.look.theme = request.theme;
    })?;
    Ok(imported)
}

#[tauri::command]
async fn get_settings() -> Result<config::Config, String> {
    blocking(config::get).await
}

#[tauri::command]
fn set_webview_language(polish: bool) {
    config::set_webview_language(polish);
}

#[tauri::command]
fn set_system_bars(top: String, bottom: String, dark_icons: bool) {
    #[cfg(target_os = "android")]
    android::set_system_bars(&top, &bottom, dark_icons);
    #[cfg(not(target_os = "android"))]
    let _ = (top, bottom, dark_icons);
}

/// Saves the settings window. New passwords go to the keyring, the rest to
/// config.toml. A new account needs a password (unless the keyring has one)
/// and gets its own mail folder.
#[tauri::command]
async fn save_settings(app: AppHandle, settings: config::Config, passwords: HashMap<String, String>) -> Result<(), String> {
    blocking(move || {
        let before = config::get()?;
        let mut settings = settings;
        let data = config::data_dir();
        let mut stores: std::collections::HashSet<_> = before.accounts.iter().map(|a| a.store.clone()).collect();
        let mut ids = std::collections::HashSet::new();
        let mut addresses = std::collections::HashSet::new();
        for account in &mut settings.accounts {
            account.address = account.address.trim().to_string();
            if account.address.is_empty() {
                return Err("Every account needs an email address".into());
            }
            if !addresses.insert(account.address.to_lowercase()) {
                return Err(format!("An account already uses {}", account.address));
            }
            let earlier = account.id.and_then(|id| before.accounts.iter().find(|a| a.id == Some(id)));
            if let Some(id) = earlier.and_then(|a| a.id)
                && !ids.insert(id)
            {
                return Err(format!("Account repeated: {}", account.address));
            }
            match passwords.get(&account.address).filter(|p| !p.is_empty()) {
                Some(p) => secrets::store(&account.address, p)?,
                None if before.account(&account.address).is_none() && secrets::password(&account.address).is_err() => {
                    return Err(format!("Enter the password for {}", account.address));
                }
                None => {}
            }
            if let Some(earlier) = earlier {
                account.store = earlier.store.clone();
            } else {
                let id = uuid::Uuid::new_v4();
                account.id = Some(id);
                account.store = config::reserve_store(&data, id, &stores, false).map_err(|e| e.to_string())?;
                stores.insert(account.store.clone());
            }
            store::ensure(&config::mail_dir(account)).map_err(|e| e.to_string())?;
            if account.auto_encrypt == Some(true)
                && earlier.is_none_or(|a| a.auto_encrypt != Some(true))
                && !openpgp::has_key(account)
            {
                openpgp::generate(account)?;
            }
        }
        #[cfg(target_os = "android")]
        let first_account = before.accounts.is_empty() && !settings.accounts.is_empty();
        config::update(|c| *c = settings)?;
        #[cfg(target_os = "android")]
        {
            if first_account {
                request_notifications(&app);
            }
            android::sync_background_check();
        }
        watch_all(app);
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
async fn move_messages(account: String, folder: String, ids: Vec<String>, to: String) -> Result<Vec<String>, String> {
    blocking(move || maildir::move_to(&account, &folder, &ids, &to)).await
}

#[tauri::command]
async fn empty_folder(account: String, folder: String) -> Result<usize, String> {
    blocking(move || maildir::empty(&account, &folder)).await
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
async fn open_attachment(app: AppHandle, account: String, folder: String, id: String, index: usize) -> Result<(), String> {
    let path = blocking(move || {
        let (name, bytes) = maildir::attachment(&account, &folder, &id, index)?;
        let name = safe_name(&name);
        let ext = Path::new(&name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let is_program = PROGRAMS.contains(&ext.as_str());
        #[cfg(windows)]
        let is_program = is_program || WINDOWS_PROGRAMS.contains(&ext.as_str());
        #[cfg(target_os = "android")]
        let is_program = is_program || ext == "apk";
        if is_program {
            return Err(format!("Origami doesn't open programs from mail (.{ext}). Save it if you trust the sender."));
        }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
        let dir = config::cache_dir().join("attachments").join(stamp.to_string());
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path)
    })
    .await?;
    #[cfg(target_os = "android")]
    {
        let _ = app;
        blocking(move || android::open_attachment(&path)).await
    }
    #[cfg(not(target_os = "android"))]
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct SavedAttachment {
    name: String,
    download_path: Option<String>,
}

/// Saves an attachment to Downloads on desktop, or to the chosen document on Android.
#[tauri::command]
async fn save_attachment(app: AppHandle, account: String, folder: String, id: String, index: usize) -> Result<Option<SavedAttachment>, String> {
    blocking(move || {
        let (name, bytes) = maildir::attachment(&account, &folder, &id, index)?;
        let name = safe_name(&name);
        #[cfg(target_os = "android")]
        return android::save_attachment(&app, &name, &bytes);
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            let dir = dirs::download_dir().or_else(dirs::home_dir).ok_or("No Downloads folder")?;
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = free_path(&dir, &name);
            fs::write(&path, bytes).map_err(|e| e.to_string())?;
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            Ok(Some(SavedAttachment { name, download_path: Some(path.to_string_lossy().into_owned()) }))
        }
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
    #[cfg(windows)]
    let clean = {
        let clean = clean.replace([':', '*', '?', '"', '<', '>', '|'], "_").trim_end_matches(['.', ' ']).to_string();
        let stem = clean.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let numbered_device = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
        if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered_device { format!("_{clean}") } else { clean }
    };
    if clean.is_empty() { "attachment".into() } else { clean }
}

/// `dir/name`, or `dir/name (2).ext` and so on when that's taken.
#[cfg(not(target_os = "android"))]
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
async fn list_folders() -> Result<Vec<maildir::Mailbox>, String> {
    blocking(|| Ok(maildir::mailboxes())).await
}

#[tauri::command]
async fn list_messages(account: String, folder: String) -> Result<Vec<maildir::Summary>, String> {
    blocking(move || if account == maildir::ALL { maildir::list_all(&folder) } else { maildir::list(&account, &folder) }).await
}

#[tauri::command]
async fn search(account: String, folder: String, query: String) -> Result<Vec<maildir::Summary>, String> {
    blocking(move || {
        if account == maildir::ALL {
            let mut lists = Vec::new();
            for source in maildir::sources() {
                if maildir::folder_dir(&source.root, &folder).is_none() && !query.to_lowercase().contains("in:") {
                    continue;
                }
                let hits = index::search(&source.account, &folder, &query)?;
                lists.push(maildir::summaries(&source.account, &hits)?);
            }
            return Ok(maildir::merge_all(lists));
        }
        let hits = index::search(&account, &folder, &query)?;
        maildir::summaries(&account, &hits)
    })
    .await
}

#[tauri::command]
async fn conversation(account: String, folder: String, id: String) -> Result<Vec<maildir::Summary>, String> {
    blocking(move || maildir::conversation(&account, &folder, &id)).await
}

#[tauri::command]
async fn get_message(account: String, folder: String, id: String) -> Result<maildir::Full, String> {
    blocking(move || maildir::get(&account, &folder, &id)).await
}

/// Seen (`S`) and flagged (`F`); replied and forwarded are set by sending.
#[tauri::command]
async fn set_flags(account: String, folder: String, id: String, add: String, remove: String) -> Result<(), String> {
    if !add.chars().chain(remove.chars()).all(|c| "FS".contains(c)) {
        return Err("Unsupported flag".into());
    }
    blocking(move || maildir::set_flags(&account, &folder, &id, &add, &remove)).await
}

#[tauri::command]
async fn new_draft(account: String) -> Result<send::Draft, String> {
    blocking(move || send::new(&account)).await
}

/// `mode`: `reply`, `all` or `forward`.
#[tauri::command]
async fn answer(account: String, folder: String, id: String, mode: String) -> Result<send::Draft, String> {
    blocking(move || send::answer(&account, &folder, &id, send::Mode::parse(&mode)?)).await
}

#[tauri::command]
async fn resume_draft(account: String, id: String) -> Result<send::Draft, String> {
    blocking(move || send::resume(&account, &id)).await
}

#[tauri::command]
async fn save_draft(draft: send::Draft) -> Result<send::SavedDraft, String> {
    blocking(move || send::save(&draft)).await
}

#[tauri::command]
async fn discard_draft(account: String, id: String) -> Result<(), String> {
    blocking(move || send::discard(&account, &id)).await
}

#[tauri::command]
async fn send_draft(draft: send::Draft) -> Result<send::SendOutcome, String> {
    blocking(move || send::send(&draft)).await
}

/// The system file picker, for attachments.
#[tauri::command]
async fn pick_files(app: AppHandle) -> Result<Vec<FileInfo>, String> {
    blocking(move || {
        let picked = app.dialog().file().set_title("Attach files").blocking_pick_files().unwrap_or_default();
        #[cfg(target_os = "android")]
        return android::stage_attachments(&app, picked);
        #[cfg(not(target_os = "android"))]
        {
            let paths: Vec<String> = picked.into_iter().filter_map(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned()).collect();
            Ok(describe_files(&paths))
        }
    })
    .await
}

/// Names and sizes of files to attach (dropped on the window or from a draft).
#[tauri::command]
fn file_info(paths: Vec<String>) -> Vec<FileInfo> {
    describe_files(&paths)
}

fn describe_files(paths: &[String]) -> Vec<FileInfo> {
    paths
        .iter()
        .filter_map(|p| {
            let meta = fs::metadata(p).ok().filter(|m| m.is_file())?;
            let name = Path::new(p).file_name()?.to_string_lossy().into_owned();
            Some(FileInfo { path: p.clone(), name, size: meta.len() })
        })
        .collect()
}

// ── OpenPGP ──

fn account_by(address: &str) -> Result<config::Account, String> {
    config::get()?.account(address).cloned().ok_or_else(|| format!("No account {address}"))
}

/// The account's own key, if it has one.
#[tauri::command]
async fn openpgp_own(account: String) -> Result<Option<openpgp::KeyInfo>, String> {
    blocking(move || Ok(openpgp::own_info(&account_by(&account)?))).await
}

#[tauri::command]
async fn openpgp_generate(account: String) -> Result<openpgp::KeyInfo, String> {
    blocking(move || openpgp::generate(&account_by(&account)?)).await
}

/// Imports a secret key from a file picked by the user.
#[tauri::command]
async fn openpgp_import_secret(account: String, path: String, passphrase: String) -> Result<openpgp::KeyInfo, String> {
    blocking(move || {
        let bytes = read_picked(&path)?;
        openpgp::import_secret(&account_by(&account)?, &bytes, &passphrase)
    })
    .await
}

/// Saves a public key to Downloads on desktop or a picked document on Android.
#[tauri::command]
async fn openpgp_export(app: AppHandle, account: String, title: String) -> Result<Option<String>, String> {
    blocking(move || {
        let text = openpgp::export_public(&account_by(&account)?)?;
        let name = safe_name(&format!("{account}.asc"));
        #[cfg(target_os = "android")]
        return android::save_document(&app, &name, text.as_bytes(), &title, &title)
            .map(|saved| saved.map(|file| file.name));
        #[cfg(not(target_os = "android"))]
        {
            let _ = (app, title);
            let dir = dirs::download_dir().or_else(dirs::home_dir).ok_or("No Downloads folder")?;
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = free_path(&dir, &name);
            fs::write(&path, text).map_err(|e| e.to_string())?;
            Ok(Some(path.to_string_lossy().into_owned()))
        }
    })
    .await
}

#[tauri::command]
async fn openpgp_remove(account: String) -> Result<(), String> {
    blocking(move || {
        let account = account_by(&account)?;
        openpgp::remove_own(&account)?;
        if account.auto_encrypt == Some(true) {
            config::update(|settings| {
                if let Some(a) = settings.accounts.iter_mut().find(|a| a.id == account.id) {
                    a.auto_encrypt = Some(false);
                }
            })?;
        }
        Ok(())
    }).await
}

#[tauri::command]
async fn openpgp_people() -> Result<Vec<openpgp::KeyInfo>, String> {
    blocking(openpgp::people).await
}

#[tauri::command]
async fn openpgp_forget(address: String) -> Result<(), String> {
    blocking(move || openpgp::forget(&address)).await
}

#[tauri::command]
async fn openpgp_import_public(path: String) -> Result<Vec<String>, String> {
    blocking(move || openpgp::import_public(&read_picked(&path)?)).await
}

#[derive(Serialize)]
struct EncryptionAvailability {
    missing: Vec<String>,
    automatic: bool,
}

/// An account with a key can encrypt to people whose keys it has.
#[tauri::command]
async fn openpgp_missing(account: String, recipients: Vec<String>) -> Result<Option<EncryptionAvailability>, String> {
    blocking(move || {
        let account = account_by(&account)?;
        if !openpgp::has_key(&account) {
            return Ok(None);
        }
        Ok(Some(EncryptionAvailability {
            missing: openpgp::missing(&recipients),
            automatic: account.auto_encrypt.unwrap_or(true),
        }))
    })
    .await
}

/// A file the user picked: a path on the desktop, a content URI on Android.
fn read_picked(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("Can't read {path}: {e}"))
}

/// People to suggest while typing an address, best first.
#[tauri::command]
async fn contacts() -> Result<Vec<maildir::Contact>, String> {
    blocking(|| {
        let own: Vec<String> = config::get().map(|c| c.accounts.iter().map(|a| a.address.clone()).collect()).unwrap_or_default();
        Ok(maildir::contacts(&own))
    })
    .await
}

#[tauri::command]
async fn desktop() -> Result<desktop::Desktop, String> {
    blocking(|| Ok(desktop::read())).await
}

/// A password just typed, else the one Evolution saved for the account,
/// else the one Origami already keeps for this address.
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

fn watch_all(app: AppHandle) {
    let roots: Vec<PathBuf> = maildir::sources().into_iter().map(|s| s.root).filter(|r| r.is_dir()).collect();
    watch::watch(app, &roots);
}

fn wake() {
    request_check(CheckRequest::All);
}

fn request_check(request: CheckRequest) {
    if let Some(Ok(tx)) = WAKE.get().map(|m| m.lock()) {
        let _ = tx.send(request);
    }
}

/// Checks each account on its own schedule and handles immediate requests.
fn checker(app: AppHandle, wake: mpsc::Receiver<CheckRequest>) {
    let mut last: HashMap<Option<uuid::Uuid>, Instant> = HashMap::new();
    let mut forced = true;
    let mut requested = std::collections::HashSet::new();
    loop {
        let accounts = config::get().map(|c| c.accounts).unwrap_or_default();
        let due: Vec<&config::Account> = accounts
            .iter()
            .filter(|a| forced || a.id.is_some_and(|id| requested.contains(&id)) || last.get(&a.id).is_none_or(|t| t.elapsed() >= Duration::from_secs(u64::from(a.check_minutes.max(1)) * 60)))
            .collect();
        // ORIGAMI_MAILDIR reads a Maildir as it is; ORIGAMI_OFFLINE never fetches (demos, tests).
        let offline = crate::config::env("MAILDIR").is_some() || crate::config::env("OFFLINE").is_some();
        if !due.is_empty() && !offline
            && let Some(_guard) = fetch::try_lock_check()
        {
            publish(&app, MailStatus::Checking);
            let (mut new, mut errors) = (Vec::new(), Vec::new());
            for account in due {
                last.insert(account.id, Instant::now());
                match secrets::password(&account.address).and_then(|p| fetch::check(account, &p)) {
                    Ok(report) => new.extend(report.new),
                    Err(e) if accounts.len() > 1 => errors.push(format!("{}: {e}", account.address)),
                    Err(e) => errors.push(e),
                }
            }
            notify(&app, &new);
            let at = chrono::Local::now().format("%H:%M").to_string();
            publish(&app, match errors.into_iter().next() {
                Some(message) => MailStatus::Error { message },
                None => MailStatus::Done { at, new: new.len() },
            });
        }
        // A minute is the smallest scheduled interval. Coalesce immediate requests.
        forced = false;
        requested.clear();
        if let Ok(first) = wake.recv_timeout(Duration::from_secs(60)) {
            for request in std::iter::once(first).chain(wake.try_iter()) {
                match request {
                    CheckRequest::All => forced = true,
                    CheckRequest::Account(id) => { requested.insert(id); }
                }
            }
        }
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
        many if config::polish() => format!("Nowe wiadomości: {}", many.len()),
        many => format!("{} new messages", many.len()),
    };
    let _ = app.notification().builder().title("Origami").body(body).show();
}

#[cfg(target_os = "android")]
fn request_notifications(app: &AppHandle) {
    let notification = app.notification();
    if matches!(notification.permission_state(), Ok(tauri_plugin_notification::PermissionState::Prompt)) {
        let _ = notification.request_permission();
    }
}

/// File IO, network, MIME parsing and image work: keep it off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_fs::init()).plugin(android::plugin());
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            #[cfg(mobile)]
            config::init_dirs(app.handle())?;
            #[cfg(target_os = "android")]
            {
                tls::init_android()?;
                android::sync_background_check();
            }
            let (tx, rx) = mpsc::channel();
            let _ = WAKE.set(Mutex::new(tx));
            let handle = app.handle().clone();
            std::thread::spawn(move || checker(handle, rx));
            watch_all(app.handle().clone());
            std::thread::spawn(index::warm);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            setup_state,
            test_account,
            discover_account,
            check_account_password,
            finish_setup,
            get_settings,
            set_webview_language,
            set_system_bars,
            save_settings,
            trust_sender,
            move_messages,
            empty_folder,
            open_link,
            open_attachment,
            save_attachment,
            reveal,
            check_mail,
            mail_status,
            list_folders,
            list_messages,
            search,
            conversation,
            get_message,
            set_flags,
            new_draft,
            answer,
            resume_draft,
            save_draft,
            discard_draft,
            send_draft,
            pick_files,
            file_info,
            contacts,
            openpgp_own,
            openpgp_generate,
            openpgp_import_secret,
            openpgp_export,
            openpgp_remove,
            openpgp_people,
            openpgp_forget,
            openpgp_import_public,
            openpgp_missing,
            desktop
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
